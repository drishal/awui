// A chat the server opens read-only (a handoff's briefing writer): which harnesses can honour that, and how each one does.
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { claudePermissionArgs } from "../../src/server/harness/claude.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { OMP_READ_ONLY_ARGS } from "../../src/server/harness/omp.js";
import { PI_READ_ONLY_ARGS, PiAdapter } from "../../src/server/harness/pi.js";
import { AwuiAdapter } from "../../src/server/harness/awui.js";

const here = path.join(import.meta.dirname, "..", "..", "src", "server", "harness");

describe("opening a harness read-only", () => {
  it("gives Pi only its reading tools, and no MCP servers, whatever else is installed", () => {
    expect([...PI_READ_ONLY_ARGS]).toEqual(["--no-tools", "--tools", "read,grep,find,ls", "--no-mcp"]);
    class Probe extends PiAdapter {
      args(readOnly: boolean) {
        return this.toolArgs(readOnly);
      }
      argv(readOnly: boolean) {
        return this.spawnArgs({ cwd: "/p", readOnly }, "/sessions");
      }
    }
    const pi = new Probe({ command: "pi", home: "/nowhere" } as never);
    expect(pi.args(true)).toEqual([...PI_READ_ONLY_ARGS]);
    expect(pi.args(false)).toEqual([]);
    expect(pi.capabilities.supportsReadOnlyOpen).toBe(true);
  });

  it("puts a read-only Pi chat's tool flags after config.yml's own arguments, so a --tools there cannot undo them", () => {
    class Probe extends PiAdapter {
      argv(readOnly: boolean) {
        return this.spawnArgs({ cwd: "/p", readOnly }, "/sessions");
      }
    }
    const pi = new Probe({ command: "pi", args: ["--tools", "read,bash,edit,write", "--verbose"] });
    const argv = pi.argv(true);
    // The last --tools is the allowlist; the config's own came first.
    expect(argv.lastIndexOf("--tools")).toBeGreaterThan(argv.indexOf("--verbose"));
    expect(argv[argv.lastIndexOf("--tools") + 1]).toBe("read,grep,find,ls");
    expect(argv.indexOf("--no-tools")).toBeGreaterThan(argv.indexOf("--verbose"));
    // And the session directory still comes last of all.
    expect(argv.slice(-2)).toEqual(["--session-dir", "/sessions"]);
    // An ordinary chat gets only the config's own tool flags, and the session directory last.
    const plain = pi.argv(false);
    expect(plain).not.toContain("--no-tools");
    expect(plain).not.toContain("--no-mcp");
    expect(plain.filter((a) => a === "--tools")).toHaveLength(1);
    expect(plain.slice(-2)).toEqual(["--session-dir", "/sessions"]);
  });

  it("gives omp an allowlist of its three reading built-ins (it has no denylist), no extensions, and approval for the rest", () => {
    // `--no-tools` is for the built-ins; extensions are off, and anything else that is let through must be approved.
    expect([...OMP_READ_ONLY_ARGS]).toEqual(["--no-tools", "--tools=read,grep,glob", "--no-extensions", "--approval-mode=always-ask"]);
  });

  it("starts Claude Code in plan mode and drops a bypass flag, and leaves an ordinary chat's arguments alone", () => {
    expect(claudePermissionArgs(["--verbose", "--dangerously-skip-permissions"], true)).toEqual(["--verbose", "--permission-mode", "plan"]);
    expect(claudePermissionArgs(["--allow-dangerously-skip-permissions"], true)).toEqual(["--permission-mode", "plan"]);
    expect(claudePermissionArgs(["--verbose", "--dangerously-skip-permissions"], false)).toEqual(["--verbose", "--dangerously-skip-permissions"]);
  });

  it("declares it only where the adapter really does it: Pi, omp, Claude Code, Codex, Awui, and the fake", () => {
    const declares = (file: string) => /supportsReadOnlyOpen: true/.test(readFileSync(path.join(here, file), "utf8"));
    for (const file of ["pi.ts", "omp.ts", "claude.ts", "codex.ts", "awui.ts", "fake.ts"]) expect(declares(file), file).toBe(true);
    // None of these has a way to start with its writing and running tools off, so none may be a writer.
    for (const file of ["hermes.ts", "opencode.ts", "grok.ts", "dsh.ts", "acp.ts"]) expect(declares(file), file).toBe(false);
    expect(new FakeAdapter().capabilities.supportsReadOnlyOpen).toBe(true);
    expect(AwuiAdapter.prototype).toBeDefined();
  });
});
