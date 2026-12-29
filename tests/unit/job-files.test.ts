// A running job's own output file (src/server/harness/job-files.ts): which files a call may name, what a look at
// one says, and how a chat's row follows it to its end. The Rust twin is crates/awui-harness/src/job_files.rs.
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { readRules } from "../../src/server/normalizer/reader.js";
import { JobFollower, jobFileOf, progressWidget, readJobFile } from "../../src/server/harness/job-files.js";
import { jobsFromCall } from "../../src/server/harness/jobs.js";
import type { BackgroundJob, ChatItem } from "../../src/shared/protocol.js";

let root = "";
const uid = process.getuid?.() ?? 0;
beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), "awui-job-files-"));
});
afterEach(() => {
  rmSync(root, { recursive: true, force: true });
});
const folder = (...parts: string[]) => {
  const dir = join(root, ...parts);
  mkdirSync(dir, { recursive: true });
  return dir;
};

describe("job files", () => {
  it("reads a Claude Code task's file as it grows", async () => {
    const file = join(folder(`claude-${uid}`, "p", "s", "tasks"), "b1.output");
    writeFileSync(file, "Running 4 tests using 1 worker\n[1/4] a.spec.ts › one\n");
    expect(jobFileOf("b1", `Command running in background with ID: b1. Output is being written to: ${file}. You will be notified.`)).toBe(file);
    const first = await readJobFile("b1", file);
    expect(first?.patch.widget?.blocks[0]).toMatchObject({ kind: "meter", text: "0/4 tests", value: 0 });
    expect(await readJobFile("b1", file, first?.stamp)).toBeNull();
    writeFileSync(file, "Running 4 tests using 1 worker\n[1/4] a › one\n[2/4] a › two\n");
    expect((await readJobFile("b1", file, first?.stamp))?.patch.widget?.blocks[0]).toMatchObject({ text: "1/4 tests" });
  });

  it("opens only the job's own file, never through a link", async () => {
    const dir = folder(`claude-${uid}`, "p", "s", "tasks");
    writeFileSync(join(dir, "secret"), "x");
    symlinkSync(join(dir, "secret"), join(dir, "b2.output"));
    expect(await readJobFile("b2", join(dir, "b2.output"))).toBeNull();
    for (const path of ["/etc/passwd", `/tmp/claude-${uid + 1}/x/tasks/b2.output`, "/tmp/tasks/b2.output"]) expect(jobFileOf("b2", `Output is being written to: ${path}.`)).toBeNull();
    expect(jobFileOf("jw-0011aabb", "jobwatch: jw-0011aabb /home/x/../y/jobs/jw-0011aabb.log")).toBeNull();
  });

  it("says a count alone when a tool never says its total", () => {
    expect(progressWidget({ total: 0, done: 5, failed: 1, current: "adds" })).toEqual({
      stage: "adds",
      blocks: [{ kind: "stat", items: [{ label: "tests", text: "5" }, { label: "failed", text: "1", tone: "error" }] }],
    });
  });

  it("knows a jobwatch call from one that only prints its words", () => {
    const said = "jobwatch: jw-0011aabb /state/awui/jobs/jw-0011aabb.log\nRunning in the tmux session t";
    expect(jobsFromCall("bash", { command: "cd app && awui jobwatch --tmux t npm test" }, null, said)).toEqual([{ id: "jw-0011aabb", kind: "shell", status: "running", label: "npm test" }]);
    expect(jobsFromCall("shell", { command: ["awui-serve", "jobwatch", "cargo", "build"] }, null, said)?.[0]?.label).toBe("cargo build");
    expect(jobsFromCall("bash", { command: "cat notes.txt" }, null, said)).toBeNull();
    expect(jobsFromCall("bash", { command: "awui jobwatch --help" }, null, "awui jobwatch [--tmux NAME]")).toBeNull();
  });

  it("asks once how an unknown job counts, then reads its lines itself", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    try {
      const log = join(folder("jobs"), "jw-0011aabb.log");
      const linked = (n: number) => writeFileSync(log, Array.from({ length: n }, (_, i) => `Linked ${i + 1} of 9 files`).join("\n"));
      linked(3);
      writeFileSync(log.replace(/log$/, "pid"), String(process.pid));
      let job: BackgroundJob = { id: "jw-0011aabb", kind: "shell", status: "running", label: "./link.sh" };
      const learn = vi.fn(async (_id: string, output: string) => readRules('{"unit":"files","rules":["Linked {done} of {total} files"]}', output));
      const follower = new JobFollower(() => job.status, (_id, patch) => (job = { ...job, ...patch }), learn);
      follower.follow([{ kind: "tool", id: "t", jobs: [job], output: `jobwatch: jw-0011aabb ${log}\n` } as unknown as ChatItem]);
      await vi.advanceTimersByTimeAsync(1000);
      await vi.waitFor(() => expect(job.output).toContain("Linked 3"));
      expect(learn).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(20_000);
      linked(5);
      for (let n = 0; n < 4; n += 1) await vi.advanceTimersByTimeAsync(1000).then(() => new Promise((resolve) => setImmediate(resolve)));
      await vi.waitFor(async () => {
        await vi.advanceTimersByTimeAsync(1000);
        expect(job.widget).toMatchObject({ blocks: [{ label: "Files", text: "5/9 files" }] });
      });
      linked(7);
      await vi.waitFor(async () => {
        await vi.advanceTimersByTimeAsync(1000);
        expect(job.widget).toMatchObject({ blocks: [{ text: "7/9 files" }] });
      });
      expect(learn).toHaveBeenCalledTimes(1);
      follower.stop();
    } finally {
      vi.useRealTimers();
    }
  });

  it("follows a jobwatch job until its exit file says how it went", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      const log = join(folder("jobs"), "jw-0011aabb.log");
      writeFileSync(log, "Script started on 2026-01-01 [x]\n   Compiling a v1\r    Building [=>  ] 3/7: a\r");
      writeFileSync(log.replace(/log$/, "pid"), String(process.pid));
      let job: BackgroundJob = { id: "jw-0011aabb", kind: "shell", status: "running", label: "cargo build" };
      const item = { kind: "tool", id: "t", jobs: [job], output: `jobwatch: jw-0011aabb ${log}\nmore` } as unknown as ChatItem;
      const follower = new JobFollower(() => job.status, (_id, patch) => (job = { ...job, ...patch }));
      const look = async (until: () => boolean) => {
        await vi.advanceTimersByTimeAsync(1000);
        await vi.waitFor(() => expect(until()).toBe(true));
      };
      follower.follow([item]);
      await look(() => job.widget !== undefined);
      expect(job).toMatchObject({ status: "running", widget: { blocks: [{ label: "Crates", text: "3/7 crates" }] }, output: "Building [=>  ] 3/7: a" });
      writeFileSync(log.replace(/log$/, "exit"), "101\n");
      await look(() => job.status !== "running");
      expect(job).toMatchObject({ status: "failed", exitCode: 101 });
      follower.stop();
    } finally {
      vi.useRealTimers();
    }
  });
});
