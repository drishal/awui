// Drives one shell through a spawnPty and reports what its terminal looks like from inside: whether the pty is its
// controlling tty (/dev/tty opens, the terminal has a foreground process group) and whether ^C reaches a foreground job.
// Shared by tests/unit/terminal-backend.test.ts (node-pty, in process) and, through pty-probe-bun.mjs, the Bun.Terminal branch.
export function runPtyProbe(spawnPty, cwd) {
  return new Promise((resolve, reject) => {
    const pty = spawnPty("/bin/sh", { name: "xterm-256color", cols: 100, rows: 30, cwd, env: { PATH: process.env.PATH ?? "/usr/bin:/bin", HOME: cwd } });
    let out = "";
    let sent = false;
    const timer = setTimeout(() => { pty.kill(); reject(new Error(`probe timed out; output so far: ${JSON.stringify(out)}`)); }, 8_000);
    pty.onData((d) => {
      out += d;
      // Interrupt the sleep only once the shell has started it, so the ^C cannot land before the job exists.
      // ^C flushes the terminal's input queue, so what follows it is typed afterwards, not queued behind it.
      if (!sent && out.includes("SLEEPING")) {
        sent = true;
        setTimeout(() => { pty.write("\x03"); setTimeout(() => pty.write("echo STATUS_$?\necho PROBE\"_END\"\n"), 300); }, 150);
      }
      if (out.includes("PROBE_END")) { clearTimeout(timer); pty.write("exit\n"); }
    });
    pty.onExit(() => { clearTimeout(timer); resolve({ pid: pty.pid, out }); });
    // The marker words are built from two pieces so the shell's echo of the typed line never matches them.
    pty.write([
      "echo CTTY_$( (: </dev/tty) 2>/dev/null && echo yes || echo no)",
      "echo TERM_$TERM",
      "echo SIZE_$(stty size)",
      "echo TPGID_$(ps -o tpgid= -p $$ | tr -d ' ')",
      "echo SLEEP\"ING\"; sleep 30",
      "",
    ].join("\n"));
  });
}

/** The probe's report as a plain object. */
export function readProbe(out) {
  // A value starts with a word character, which the echoed command line ("CTTY_$(...") never has after the underscore.
  const get = (key) => new RegExp(`${key}_(\\w[\\w-]*(?: \\w+)?)`).exec(out)?.[1];
  return { ctty: get("CTTY"), term: get("TERM"), size: get("SIZE"), tpgid: Number(get("TPGID")), status: get("STATUS") };
}
