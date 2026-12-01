// Drives one shell through a spawnPty and reports what its terminal looks like from inside: whether the pty is its
// controlling tty (/dev/tty opens, and where ps can say so, the terminal has a foreground process group) and whether ^C reaches a foreground job.
// Shared by tests/unit/terminal-backend.test.ts (node-pty, in process) and, through pty-probe-bun.mjs, the Bun.Terminal branch.
// The shell is $AWUI_PROBE_SHELL (default /bin/sh), so the probe can be run against dash and bash, whose prompts and line editing differ.
export function runPtyProbe(spawnPty, cwd) {
  return new Promise((resolve, reject) => {
    const pty = spawnPty(process.env.AWUI_PROBE_SHELL || "/bin/sh", {
      name: "xterm-256color", cols: 100, rows: 30, cwd,
      env: { PATH: process.env.PATH ?? "/usr/bin:/bin", HOME: cwd },
    });
    let out = "";
    let sleeping = -1;
    let statusSent = false;
    let exiting = false;
    let nudge = null;
    // A timed-out probe must not leave its shell (or the sleep) behind: both are in the shell's own group.
    const timer = setTimeout(() => { clearInterval(nudge); try { process.kill(-pty.pid, "SIGKILL"); } catch { /* already gone */ } pty.kill(); reject(new Error(`probe timed out; output so far: ${JSON.stringify(out)}`)); }, 8_000);
    pty.onData((d) => {
      out += d;
      // JOB_<pid> is printed by the job itself, so ^C is only sent once the foreground job exists (the shell would
      // otherwise drop the whole line on an early ^C and the probe would pass without ever running `sleep`).
      if (sleeping < 0 && /JOB_\d+/.test(out)) {
        sleeping = out.length;
        // Resend ^C until the shell is back at its prompt after one (the tty echoes "^C" even for one that found no job
        // to interrupt, so the echo alone proves nothing); the first waits a beat for the job's exec of `sleep`.
        nudge = setInterval(() => pty.write("\x03"), 300);
        setTimeout(() => pty.write("\x03"), 100);
      }
      // ^C flushes the terminal's input queue, so what follows it is typed afterwards, not queued behind it.
      if (sleeping >= 0 && !statusSent && /\^C[^]*PROBE_PS1> /.test(out.slice(sleeping))) {
        statusSent = true;
        clearInterval(nudge);
        setTimeout(() => pty.write("echo STATUS_$?\necho PROBE\"_END\"\n"), 200);
      }
      if (!exiting && out.includes("PROBE_END")) { exiting = true; clearTimeout(timer); pty.write("exit\n"); }
    });
    pty.onExit(() => { clearTimeout(timer); clearInterval(nudge); resolve({ pid: pty.pid, out }); });
    // The markers carry a value (a pid, a word) the shell's echo of the typed line never has, so only real output matches.
    pty.write([
      // A fixed prompt to wait for: dash says "$ " (or "# " as root), bash "sh-5.2$ " with bracketed-paste escapes, and a
      // distribution's /etc/bash.bashrc may set its own, so it is set from inside rather than through the environment.
      "PS1='PROBE_PS1> '",
      "echo CTTY_$( (: </dev/tty) 2>/dev/null && echo yes || echo no)",
      "echo TERM_$TERM",
      "echo SIZE_$(stty size)",
      "echo TPGID_$(ps -o tpgid= -p $$ 2>/dev/null | tr -d ' ')",
      "sh -c 'echo JOB_$$; exec sleep 30'",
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
