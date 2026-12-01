// Drives one shell through a spawnPty and reports what its terminal looks like from inside: whether the pty is its
// controlling tty (/dev/tty opens, and where ps can say so, the terminal has a foreground process group) and whether ^C reaches a foreground job.
// Shared by tests/unit/terminal-backend.test.ts (node-pty, in process) and, through pty-probe-bun.mjs, the Bun.Terminal branch.
export function runPtyProbe(spawnPty, cwd) {
  return new Promise((resolve, reject) => {
    const pty = spawnPty("/bin/sh", { name: "xterm-256color", cols: 100, rows: 30, cwd, env: { PATH: process.env.PATH ?? "/usr/bin:/bin", HOME: cwd } });
    let out = "";
    let sleeping = -1;
    let statusSent = false;
    let exiting = false;
    let nudge = null;
    // A timed-out probe must not leave its shell (or the sleep) behind: both are in the shell's own group.
    const timer = setTimeout(() => { clearInterval(nudge); try { process.kill(-pty.pid, "SIGKILL"); } catch { /* already gone */ } pty.kill(); reject(new Error(`probe timed out; output so far: ${JSON.stringify(out)}`)); }, 8_000);
    pty.onData((d) => {
      out += d;
      if (sleeping < 0 && out.includes("SLEEPING")) {
        sleeping = out.length;
        // Resend ^C until the shell is back at a prompt after one (the tty echoes "^C" even for one that found no job
        // to interrupt, so the echo alone proves nothing); the first waits a beat for `sleep` to start.
        nudge = setInterval(() => pty.write("\x03"), 300);
        setTimeout(() => pty.write("\x03"), 150);
      }
      // ^C flushes the terminal's input queue, so what follows it is typed afterwards, not queued behind it.
      if (sleeping >= 0 && !statusSent && /\^C\r?\n\$ /.test(out.slice(sleeping))) {
        statusSent = true;
        clearInterval(nudge);
        setTimeout(() => pty.write("echo STATUS_$?\necho PROBE\"_END\"\n"), 200);
      }
      if (!exiting && out.includes("PROBE_END")) { exiting = true; clearTimeout(timer); pty.write("exit\n"); }
    });
    pty.onExit(() => { clearTimeout(timer); clearInterval(nudge); resolve({ pid: pty.pid, out }); });
    // The marker words are built from two pieces so the shell's echo of the typed line never matches them.
    pty.write([
      "echo CTTY_$( (: </dev/tty) 2>/dev/null && echo yes || echo no)",
      "echo TERM_$TERM",
      "echo SIZE_$(stty size)",
      "echo TPGID_$(ps -o tpgid= -p $$ 2>/dev/null | tr -d ' ')",
      "echo SLEEP\"ING\"; sleep 30",
      "",
    ].join("\n"));
  });
}

/** The probe's report as a plain object. */
export function readProbe(out) {
  // A value starts with a word character, which the echoed command line ("CTTY_$(...") never has after the underscore.
  const get = (key) => new RegExp(`${key}_(\\w[\\w-]*(?: \\w+)?)`).exec(out)?.[1];
  return { ctty: get("CTTY"), term: get("TERM"), size: get("SIZE"), tpgid: get("TPGID") === undefined ? undefined : Number(get("TPGID")), status: get("STATUS") };
}
