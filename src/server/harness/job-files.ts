// A background job's own output file, read while it runs. Two kinds of job write
// one: Claude Code's `run_in_background` Bash (its result names the file) and
// `awui jobwatch` (crates/awui-cli/src/jobwatch.rs, whose first line names its own).
// Neither reports on itself before it ends, so awui looks once a second and says how
// far the build or the test run has got, read by the parser the tool rows use.
//
// The path comes from a tool's output, which a model can write: only a regular file
// of ours, named after the job, in the folder that kind of job writes to, is opened,
// and never through a link.
import { constants, type Stats } from "node:fs";
import { lstat, open, readFile, realpath } from "node:fs/promises";
import { basename, dirname, join } from "node:path";
import { progressRest, testProgress, type TestProgress } from "../../shared/output-facts.js";
import { progressByRules, type ProgressRules } from "../normalizer/reader.js";
import type { BackgroundJob, ChatItem, JobBlock, JobWidget } from "../../shared/protocol.js";

/** Read at each end of a long file: the head says the total, the tail where it is. */
const END_BYTES = 64 * 1024;
const TICK_MS = 1000;
/** How long a job may print lines no parser here knows before a model is asked how to read them (Settings → Tool cards), and how many. */
const LEARN_AFTER_MS = 15_000;
const LEARN_LINES = 3;
// eslint-disable-next-line no-control-regex
const ANSI = /\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)|[@-Z\\-_])/g;

/** A jobwatch job's id, as its launcher prints it. */
export const JOBWATCH_ID = /^jw-[0-9a-f]{8}$/;

/** What a job's progress says, as the widget every client already draws for omp's jobs. */
export function progressWidget(p: TestProgress): JobWidget {
  const unit = p.unit ?? "tests";
  const blocks: JobBlock[] = [];
  const failed = p.failed > 0 ? [{ label: "failed", text: String(p.failed), tone: "error" as const }] : [];
  if (p.total > 0) {
    const label = unit === "%" ? "Progress" : `${unit[0]?.toUpperCase()}${unit.slice(1)}`;
    blocks.push({ kind: "meter", label, value: Math.min(1, p.done / p.total), text: `${p.done}${progressRest(p)}`, tone: "success" });
    if (failed.length > 0) blocks.push({ kind: "stat", items: failed });
  } else blocks.push({ kind: "stat", items: [{ label: unit, text: String(p.done) }, ...failed] });
  return { ...(p.current ? { stage: p.current.slice(0, 120) } : {}), blocks };
}

/** The file a running job writes, from the words its call answered with; null when it names none that can be trusted. */
export function jobFileOf(id: string, output: string): string | null {
  const uid = process.getuid?.();
  if (uid === undefined || !/^[\w-]+$/.test(id)) return null;
  const watched = JOBWATCH_ID.test(id);
  const said = watched ? new RegExp(`^jobwatch: ${id} (/.+/jobs/${id}\\.log)$`, "m") : new RegExp(`Output is being written to: (/\\S+/claude-${uid}/\\S+/tasks/${id}\\.output)\\b`);
  const path = said.exec(output)?.[1];
  return path && !path.split("/").includes("..") ? path : null;
}

interface Reading {
  stamp: string;
  patch: Partial<BackgroundJob>;
}

const ours = (s: Stats): boolean => s.uid === process.getuid?.();

/** How a jobwatch job stands, from the two small files its launcher leaves beside the log. */
async function watchedState(log: string): Promise<Partial<BackgroundJob>> {
  const beside = async (end: string) => (await readFile(log.replace(/log$/, end), "utf8").catch(() => "")).trim();
  const ended = (text: string): Partial<BackgroundJob> | null => (text === "stopped" ? { status: "stopped" } : /^\d+$/.test(text) ? { status: text === "0" ? "done" : "failed", exitCode: Number(text) } : null);
  const said = ended(await beside("exit"));
  if (said) return said;
  const pid = Number(await beside("pid"));
  // Not written yet: the terminal is still opening.
  if (!pid) return {};
  try {
    process.kill(pid, 0);
    return {};
  } catch {
    // Gone. Its last word may have landed since; without one it was killed, or the computer restarted.
    return ended(await beside("exit")) ?? { status: "stopped" };
  }
}

/** What a job's file says now; null when it cannot be read or is as it was at `stamp`. */
export async function readJobFile(id: string, path: string, stamp = ""): Promise<Reading | null> {
  const watched = JOBWATCH_ID.test(id);
  const dir = await realpath(dirname(path)).catch(() => null);
  if (dir === null) return watched ? { stamp: "gone", patch: { status: "stopped" } } : null;
  if (basename(dir) !== (watched ? "jobs" : "tasks") || (!watched && !dir.includes(`/claude-${process.getuid?.()}/`))) return null;
  if (!ours(await lstat(dir))) return null;
  const file = await open(join(dir, basename(path)), constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK).catch(() => null);
  if (!file) return watched ? { stamp: "gone", patch: { status: "stopped" } } : null;
  try {
    const stat = await file.stat();
    if (!stat.isFile() || !ours(stat)) return null;
    const state = watched ? await watchedState(join(dir, basename(path))) : {};
    const now = `${stat.size}:${stat.mtimeMs}:${state.status ?? ""}`;
    if (now === stamp) return null;
    const part = async (from: number, length: number) => {
      const bytes = Buffer.alloc(length);
      return bytes.toString("utf8", 0, (await file.read(bytes, 0, length, from)).bytesRead);
    };
    const long = stat.size > END_BYTES * 2;
    const raw = long ? `${await part(0, END_BYTES)}\n…[${stat.size - END_BYTES * 2} chars omitted]…\n${await part(stat.size - END_BYTES, END_BYTES)}` : await part(0, stat.size);
    // `script`, which records a jobwatch job's terminal, signs its log at both ends.
    const text = watched ? raw.replace(/^Script (?:started|done) on .*$/gm, "") : raw;
    const progress = testProgress(text);
    // A line redrawn in place shows as it stands now.
    const tail = text.replace(ANSI, "").split("\n").map((line) => line.replace(/\r+$/, "").split("\r").at(-1)).join("\n").trim();
    return { stamp: now, patch: { ...state, ...(tail ? { output: tail.length > 2000 ? `…${tail.slice(-1999)}` : tail } : {}), ...(progress ? { widget: progressWidget(progress) } : {}) } };
  } finally {
    await file.close();
  }
}

/** Follows the files of a chat's running jobs, and rests while there are none. */
export class JobFollower {
  private readonly files = new Map<string, { path: string; stamp: string; since: number; asked?: boolean; rules?: ProgressRules }>();
  private timer: NodeJS.Timeout | null = null;
  private stopped = false;

  constructor(
    /** How the chat has a job now; undefined once no call holds it. */
    private readonly statusOf: (id: string) => BackgroundJob["status"] | undefined,
    private readonly report: (id: string, patch: Partial<BackgroundJob>) => void,
    /** Ask once how a job's own lines say its progress; null when nobody can. */
    private readonly learn?: (id: string, output: string) => Promise<ProgressRules | null>,
  ) {}

  /** Take up the running jobs these items started. */
  follow(items: readonly ChatItem[]): void {
    for (const item of items) {
      if (item.kind !== "tool" || !item.jobs) continue;
      for (const job of item.jobs) {
        if (job.status !== "running" || this.files.has(job.id)) continue;
        const path = jobFileOf(job.id, item.output);
        if (path) this.files.set(job.id, { path, stamp: "", since: Date.now() });
      }
    }
    this.schedule();
  }

  stop(): void {
    this.stopped = true;
    this.files.clear();
    if (this.timer) clearTimeout(this.timer);
  }

  private schedule(): void {
    if (this.stopped || this.timer || this.files.size === 0) return;
    this.timer = setTimeout(() => void this.tick(), TICK_MS);
    this.timer.unref();
  }

  private async tick(): Promise<void> {
    for (const [id, file] of this.files) {
      // Asked before the read, so a job that ends meanwhile is read once more, whole.
      const running = this.statusOf(id) === "running";
      const now = await readJobFile(id, file.path, file.stamp).catch(() => null);
      if (this.stopped) return;
      if (now) {
        file.stamp = now.stamp;
        const { output, widget } = now.patch;
        const read = !widget && file.rules && output ? progressByRules(file.rules, output) : undefined;
        this.report(id, read ? { ...now.patch, widget: progressWidget(read) } : now.patch);
        if (widget) file.asked = true;
        else if (running && this.learn && !file.asked && output && Date.now() - file.since >= LEARN_AFTER_MS && output.split("\n").length >= LEARN_LINES) {
          file.asked = true;
          void this.learn(id, output).then(
            (rules) => {
              if (rules) Object.assign(file, { rules, stamp: "" });
            },
            () => undefined,
          );
        }
      }
      if (!running) this.files.delete(id);
    }
    this.timer = null;
    this.schedule();
  }
}
