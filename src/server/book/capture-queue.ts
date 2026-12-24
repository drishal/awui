/**
 * Automatic capture: after a chat settles, send only the new turns of its run
 * to the configured model, apply the notes and journal digest through
 * BookStore, and expire old digests once per project per server start. Work is
 * serial per chat, at most two at once in the whole server, and bounded by an
 * hourly cap. Every failure is a sentence in the status, never a broken chat.
 */
import type { ChatItem } from "../../shared/protocol.js";
import type { MemoryCaptureLast, MemoryCaptureStatus } from "../../shared/memory.js";
import type { Chat } from "../chats/chat.js";
import type { UserConfig } from "../user-config.js";
import { captureChapters, capturePrompt, digestTitle, expiredDigests, promotePrompt, promotionChapters, readCapture, readPromotion, relatedNotes, transcriptOf, worthCapturing } from "./capture.js";
import { looksSecret } from "./privacy.js";
import { captureConfigOf, captureUnavailableReason, CaptureModelError, completeCapture, type CaptureFetch, type MemoryCaptureConfig } from "./model.js";
import type { BookService } from "./service.js";
import { today } from "./text.js";

export interface CaptureQueueOptions {
  book: BookService;
  /** config.yml as it is now, re-read at each settle and after every model answer. */
  config: () => UserConfig | undefined;
  /** The server's environment, for memory.capture.api_key_env. */
  env: NodeJS.ProcessEnv;
  /** Whether the text holds a secret this server knows by value (a chat's typed secret, its environment's keys). */
  knowsSecret?: (text: string, chat: Chat) => boolean;
  fetchImpl?: CaptureFetch;
  now?: () => number;
  /** The per-call timeout; tests shorten it. Default 60 s. */
  timeoutMs?: number;
  /** Delay before the one retry on 429/5xx; tests shorten it. */
  retryDelayMs?: number;
  log?: (message: string) => void;
}

interface CaptureWork {
  chat: Chat;
  chatId: string;
  cwd: string;
  items: ChatItem[];
  title: string;
  sid: string | null;
}

/** A small counting semaphore: two jobs at once in the whole server. */
class Limiter {
  private active = 0;
  private waiting: Array<() => void> = [];
  constructor(private readonly max: number) {}
  async acquire(): Promise<void> {
    if (this.active < this.max) {
      this.active += 1;
      return;
    }
    await new Promise<void>((resolve) => this.waiting.push(resolve));
  }
  release(): void {
    const next = this.waiting.shift();
    if (next) next();
    else this.active -= 1;
  }
}

export class CaptureQueue {
  private readonly limiter = new Limiter(2);
  private readonly chains = new Map<string, Promise<void>>();
  /** The last captured item id per chat, in memory only. */
  private readonly marks = new Map<string, string>();
  private readonly calls: number[] = [];
  /** Projects whose expiry pass was attempted this server start. */
  private readonly expired = new Set<string>();
  private readonly controllers = new Set<AbortController>();
  private disposed = false;
  private last: MemoryCaptureLast | undefined;
  private readonly log: (message: string) => void;

  constructor(private readonly options: CaptureQueueOptions) {
    this.log = options.log ?? ((message) => console.error(message));
  }

  private config(): MemoryCaptureConfig {
    return captureConfigOf(this.options.config()?.memory?.capture, this.options.env);
  }

  private now(): number {
    return this.options.now?.() ?? Date.now();
  }

  private pruneCalls(): void {
    const cutoff = this.now() - 3_600_000;
    while (this.calls.length && (this.calls[0] ?? 0) < cutoff) this.calls.shift();
  }

  /** Take one call from the hourly budget; false when it is used up. */
  private spend(config: MemoryCaptureConfig): boolean {
    this.pruneCalls();
    if (this.calls.length >= config.maxPerHour) return false;
    this.calls.push(this.now());
    return true;
  }

  /** The status route's capture block: availability, the hourly count, and the last outcome. No key. */
  status(): MemoryCaptureStatus {
    const memoryOn = this.options.book.enabled();
    const config = this.config();
    const reason = this.disposed ? "The server is shutting down." : captureUnavailableReason(config, memoryOn);
    this.pruneCalls();
    return {
      available: reason === null,
      ...(reason === null ? {} : { reason }),
      usedThisHour: this.calls.length,
      ...(this.last ? { last: { ...this.last } } : {}),
    };
  }

  private record(entry: MemoryCaptureLast): void {
    this.last = entry;
  }

  private skip(model: string, detail: string): void {
    this.record({ at: this.now(), model, outcome: "skipped", notes: 0, bullets: 0, detail });
  }

  private fail(model: string, detail: string): void {
    this.record({ at: this.now(), model, outcome: "failed", notes: 0, bullets: 0, detail });
  }

  /** Tell the queue a chat went from running to idle; the work runs in the background. */
  noteSettled(chat: Chat): void {
    if (this.disposed) return;
    const memoryOn = this.options.book.enabled();
    const config = this.config();
    if (captureUnavailableReason(config, memoryOn) !== null) return;
    const project = this.options.book.projectFor(chat.workspace.path);
    this.expireOnce(project);
    const snapshot = chat.snapshot();
    const sid = shortSid(chat.sessionId ?? chat.chatId);
    const work: CaptureWork = {
      chat,
      chatId: chat.chatId,
      cwd: chat.workspace.path,
      items: snapshot.items.map((item) => ({ ...item })),
      title: chat.title || firstUserText(snapshot.items) || "session",
      sid,
    };
    this.enqueue(work);
  }

  private enqueue(work: CaptureWork): void {
    const previous = this.chains.get(work.chatId) ?? Promise.resolve();
    const next = previous
      .then(() => this.runCapture(work))
      .catch((error: unknown) => {
        this.log(`memory capture: ${error instanceof Error ? error.message : String(error)}`);
      });
    this.chains.set(work.chatId, next);
    void next.finally(() => {
      if (this.chains.get(work.chatId) === next) this.chains.delete(work.chatId);
    });
  }

  /**
   * The items added since the chat's last capture. With no mark in the list (the first capture, a resumed chat's
   * old history, an edited prompt that dropped the marked item) that is the newest prompt and what followed it.
   */
  private newItems(work: CaptureWork): ChatItem[] {
    const mark = this.marks.get(work.chatId);
    const at = mark === undefined ? -1 : work.items.findIndex((item) => item.id === mark);
    const start = at >= 0 ? at + 1 : Math.max(work.items.findLastIndex((item) => item.kind === "user" && !item.interjected), 0);
    const slice = work.items.slice(start);
    const lastId = slice.at(-1)?.id;
    if (lastId !== undefined) {
      if (this.marks.size > 1000) this.marks.delete(this.marks.keys().next().value as string);
      this.marks.set(work.chatId, lastId);
    }
    return slice;
  }

  private async runCapture(work: CaptureWork): Promise<void> {
    if (this.disposed) return;
    // Read the config again inside the serial chain: the caller may have changed it while queued.
    let memoryOn = this.options.book.enabled();
    let config = this.config();
    if (captureUnavailableReason(config, memoryOn) !== null) return;
    const items = this.newItems(work);
    const transcript = transcriptOf(items);
    const plan = worthCapturing(transcript);
    if (!plan.capture) {
      this.skip(config.model, "The run was only an acknowledgement, so there was nothing to capture.");
      return;
    }
    if (looksSecret(transcript.text) || (config.apiKey && transcript.text.includes(config.apiKey)) || this.options.knowsSecret?.(transcript.text, work.chat)) {
      this.skip(config.model, "The transcript looks like a credential, so nothing was sent.");
      return;
    }

    await this.limiter.acquire();
    if (this.disposed) {
      this.limiter.release();
      return;
    }
    // Counted after the wait, so chats that queued together cannot pass the cap together.
    if (!this.spend(config)) {
      this.limiter.release();
      this.skip(config.model, `The hourly capture limit (${config.maxPerHour}) was reached.`);
      return;
    }
    const controller = new AbortController();
    this.controllers.add(controller);
    const counted = config;
    try {
      const access = this.options.book.captureAccess(work.cwd);
      if (!access) return;
      const { store, project } = access;
      const journalOn = Boolean(project) && work.sid !== null;
      const digest = journalOn ? (store.book.journal(project).find((e) => e.sid === work.sid)?.bullets ?? []) : [];
      const chapters = plan.notes ? captureChapters(store.book, project) : [];
      const related = plan.notes ? relatedNotes(store.book, transcript.text, project) : [];
      const built = capturePrompt({ transcript: transcript.text, project, notesOn: plan.notes, journalOn, chapters, related, digest });
      const delay = this.options.retryDelayMs;
      const answer = await completeCapture({
        config,
        system: built.system,
        prompt: built.prompt,
        signal: controller.signal,
        ...(this.options.timeoutMs !== undefined ? { timeoutMs: this.options.timeoutMs } : {}),
        ...(delay !== undefined ? { retryDelayMs: delay } : {}),
        ...(this.options.fetchImpl ? { fetchImpl: this.options.fetchImpl } : {}),
      }).catch((error: unknown) => {
        if (error instanceof CaptureModelError) {
          if (error.aborted || this.disposed) return null;
          throw error;
        }
        throw error;
      });
      if (answer === null || this.disposed) return;

      // Check again that memory and capture are still on before writing anything.
      memoryOn = this.options.book.enabled();
      config = this.config();
      if (captureUnavailableReason(config, memoryOn) !== null) {
        this.skip(counted.model, "Memory capture was turned off while the model was answering, so nothing was written.");
        return;
      }
      const accessAfter = this.options.book.captureAccess(work.cwd);
      if (!accessAfter) return;
      const storeAfter = accessAfter.store;
      const projectAfter = accessAfter.project;
      const journalOnAfter = Boolean(projectAfter) && work.sid !== null;
      const read = readCapture(answer.text, { notesOn: plan.notes, journalOn: journalOnAfter, transcript: transcript.text, digest });
      const journal = read.journal && work.sid !== null && projectAfter ? { sid: work.sid, title: digestTitle(work.title), date: today(), bullets: read.journal } : undefined;
      const written = storeAfter.applyCapture({ project: projectAfter, ops: read.ops, ...(journal ? { journal } : {}), date: today() });
      const notes = written.applied.filter((a) => a.ok).length;
      const bullets = written.journalBullets;
      if (notes || bullets) {
        this.record({ at: this.now(), model: answer.model, outcome: "saved", notes, bullets });
      } else {
        this.record({ at: this.now(), model: answer.model, outcome: "nothing", notes: 0, bullets: 0 });
      }
      this.expireOnce(projectAfter);
    } catch (error) {
      if (!controller.signal.aborted && !this.disposed) {
        this.fail(counted.model, error instanceof Error ? error.message : String(error));
      }
    } finally {
      this.controllers.delete(controller);
      this.limiter.release();
    }
  }

  /**
   * Expire one project's old journal digests, once per server start: promote lasting facts, then drop the rest.
   * Only while capture is on and usable: memory alone must never delete digests the person's own Pi wrote.
   */
  expireOnce(project: string): void {
    if (!project || this.disposed || this.expired.has(project)) return;
    if (captureUnavailableReason(this.config(), this.options.book.enabled()) !== null) return;
    this.expired.add(project);
    void this.expireProject(project).catch((error: unknown) => {
      this.log(`memory expiry: ${error instanceof Error ? error.message : String(error)}`);
    });
  }

  /** One expiry pass. A failed promotion keeps the digests for the next start. */
  private async expireProject(project: string): Promise<void> {
    const config = this.config();
    const store = this.options.book.captureStore();
    if (!config.ttlDays || !store) return;
    const now = new Date(this.now());
    const due = expiredDigests(store.book.journal(project), config.ttlDays, now);
    if (!due.length || !this.spend(config)) return;
    const controller = new AbortController();
    this.controllers.add(controller);
    try {
      const built = promotePrompt({ chapters: promotionChapters(store.book, project), entries: due });
      const answer = await completeCapture({
        config,
        system: built.system,
        prompt: built.prompt,
        signal: controller.signal,
        ...(this.options.timeoutMs !== undefined ? { timeoutMs: this.options.timeoutMs } : {}),
        ...(this.options.retryDelayMs !== undefined ? { retryDelayMs: this.options.retryDelayMs } : {}),
        ...(this.options.fetchImpl ? { fetchImpl: this.options.fetchImpl } : {}),
      });
      if (this.disposed || captureUnavailableReason(this.config(), this.options.book.enabled()) !== null) return;
      const { applied } = store.applyCapture({ project, ops: readPromotion(answer.text), date: today() });
      if (applied.some((a) => !a.ok && a.note !== "already recorded")) throw new Error("journal promotion incomplete; retained for retry");
      if (store.expireJournal(project, config.ttlDays, { now, expect: due }).conflict) throw new Error("journal changed during promotion; retained for retry");
    } finally {
      this.controllers.delete(controller);
    }
  }

  /** Abort what runs and stop starting new work (server shutdown). */
  dispose(): void {
    this.disposed = true;
    for (const controller of this.controllers) controller.abort();
    this.controllers.clear();
  }
}

/** The short 8-character session id pi-book's journal headings use. */
export function shortSid(raw: string): string {
  const native = raw.includes(":") ? raw.slice(raw.indexOf(":") + 1) : raw;
  return native.replace(/-/g, "").slice(-8) || "session";
}

function firstUserText(items: ChatItem[]): string {
  for (const item of items) {
    if (item.kind === "user" && item.text.trim()) return item.text.trim().slice(0, 60);
  }
  return "";
}
