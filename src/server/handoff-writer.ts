// The briefing writer of a handoff: a model reads the chat and writes it up for the next agent. It is a fresh chat
// the server opens in the writer's harness, never a turn of the source: the source may be limited, busy, or already
// stopped, and a visible turn would change a session the user did not ask to change. The chat has none of awui's
// tools (it could otherwise delegate work), is opened read-only (OpenChatRequest.readOnly: the harness's writing and
// running tools are off, or it starts in plan or read-only mode; a harness that cannot do that is never a writer),
// is out of every list, makes no noise, and is gone when the briefing is. Its session stays in the harness's own store under a name that says what it was,
// and in awui it is hidden there too. Any failure is a reason, never an exception: the caller sends the summary it
// builds from code instead, and the source chat is never touched.
import type { WriterChoice } from "../shared/handoff.js";
import { briefingProblem, cutBriefing } from "./harness/handoff.js";
import type { ChatManager } from "./chats/manager.js";
import type { HarnessAdapter } from "./harness/types.js";
import type { WorkspaceInfo } from "../shared/protocol.js";
import { errorMessage, type Chat } from "./chats/chat.js";

/** How long a writer may take, in all: two minutes, then it is stopped and the code-built summary goes instead. */
export const WRITER_TIMEOUT_MS = 120_000;

/** `stopped`: the user cancelled it, which is not a failure to fall back from: no summary goes and no chat is made. */
export type WriterOutcome = { ok: true; briefing: string; writer: WriterChoice; cut: boolean } | { ok: false; reason: string; stopped?: true };

const STOPPED: WriterOutcome = { ok: false, reason: "The handoff was stopped", stopped: true };

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/** A hidden writer's raw answer: the text, and the model that wrote it. */
export type WriterRun = { ok: true; text: string; model: string | null } | { ok: false; reason: string; stopped?: true };

/**
 * One unattended answer from a fresh, hidden, read-only chat (see this file's header): opened bare and read-only, the
 * prompt sent, the run waited for within `timeoutMs`, the last answer read, the chat disposed on every path. Shared
 * by the handoff's briefing and the GitHub panel's pull-request draft, which differ only in what they ask and check.
 */
export async function runWriter(
  deps: { chats: ChatManager; /** Keeps a session out of the user's lists. */ hide: (sessionId: string) => Promise<void>; timeoutMs: number },
  o: {
    adapter: HarnessAdapter; model: string | null; workspace: WorkspaceInfo; prompt: string;
    purpose: NonNullable<Chat["purpose"]>;
    /** What it writes, for a reason: "a summary", "a pull request". */ noun: string;
    /** The reason a Stop gives. */ stoppedReason: string;
    /** The name its session keeps in the harness's own store, where it can rename one. */ sessionName: string;
    signal?: AbortSignal;
  },
): Promise<WriterRun> {
  const name = o.adapter.displayName;
  const stopped: WriterRun = { ok: false, reason: o.stoppedReason, stopped: true };
  // Unattended and fed text that may quote anything: never in a harness that cannot be told to change nothing.
  if (!o.adapter.capabilities.supportsReadOnlyOpen) return { ok: false, reason: `${name} cannot write ${o.noun} read-only` };
  if (o.signal?.aborted) return stopped;
  let chat;
  try {
    chat = await deps.chats.create(o.adapter, o.workspace, undefined, { bare: true, purpose: o.purpose, readOnly: true });
  } catch (error) {
    return { ok: false, reason: `${name} could not start the writer: ${errorMessage(error)}` };
  }
  const hide = () => (chat.sessionId ? deps.hide(chat.sessionId).catch(() => undefined) : Promise.resolve());
  try {
    await hide();
    if (o.signal?.aborted) return stopped;
    // A model the harness refuses leaves the writer on its default; the answer says which one wrote it.
    if (o.model && o.adapter.capabilities.supportsModelSelection) await chat.setConfig({ model: o.model }).catch(() => undefined);
    const deadline = Date.now() + deps.timeoutMs;
    try {
      await chat.send(o.prompt, "normal", [], { origin: "agent" });
    } catch (error) {
      return { ok: false, reason: `${name} refused the request: ${errorMessage(error)}` };
    }
    for (;;) {
      if (o.signal?.aborted) {
        await chat.abort().catch(() => undefined);
        return stopped;
      }
      const status = chat.status;
      if (status === "idle" || status === "error" || status === "disposed") break;
      // A writer that stops to ask for something will never be answered: nobody sees it.
      if (chat.pendingCount > 0) {
        await chat.abort().catch(() => undefined);
        return { ok: false, reason: `${name} stopped to ask a question` };
      }
      if (Date.now() > deadline) {
        await chat.abort().catch(() => undefined);
        return { ok: false, reason: `${name} did not finish within ${Math.round(deps.timeoutMs / 1000)} s` };
      }
      await sleep(25);
    }
    const items = chat.snapshot().items;
    let answer: { text: string; error?: string } | null = null;
    for (let i = items.length - 1; i >= 0; i -= 1) {
      const item = items[i];
      if (item?.kind === "assistant") {
        answer = item;
        break;
      }
    }
    if (!answer || answer.error) return { ok: false, reason: `${name} failed to write it${answer?.error ? `: ${answer.error.split("\n")[0]?.slice(0, 120)}` : ""}` };
    if (o.adapter.capabilities.supportsRename) await chat.rename(o.sessionName).catch(() => undefined);
    return { ok: true, text: answer.text, model: chat.snapshot().config.model };
  } finally {
    // On every path: a harness that learns its session id only after the first prompt has none at the first hide,
    // and a session left unhidden would show in the user's list once this chat is gone.
    await hide();
    await chat.dispose(`${o.sessionName} written`).catch(() => undefined);
  }
}

export async function writeBriefing(
  deps: { chats: ChatManager; /** Keeps a session out of the user's lists. */ hide: (sessionId: string) => Promise<void>; timeoutMs: number },
  o: { adapter: HarnessAdapter; model: string | null; workspace: WorkspaceInfo; prompt: string; title: string; /** Aborted by a Stop: the writer is stopped and closed, and nothing else follows. */ signal?: AbortSignal },
): Promise<WriterOutcome> {
  const run = await runWriter(deps, { ...o, purpose: "handoff-writer", noun: "a summary", stoppedReason: "The handoff was stopped", sessionName: `Handoff summary · ${o.title}` });
  if (!run.ok) return run.stopped ? STOPPED : run;
  const problem = briefingProblem(run.text);
  if (problem) return { ok: false, reason: problem };
  const briefing = cutBriefing(run.text.trim());
  return { ok: true, briefing, writer: { harness: o.adapter.id, model: run.model }, cut: briefing !== run.text.trim() };
}
