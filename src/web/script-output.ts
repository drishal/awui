// A script's output (Pi's codemode) in the pieces its body draws. The server already took Pi's report header off
// (codemode.ts); what is left is up to three things in one string, which read as one blob when shown raw:
//   - what the script logged, inside `<console_output>…</console_output>`;
//   - a failure: "Script error:\n<message>", then Pi's list of the calls made before it, which the calls list says;
//   - what the script returned: one value, or several each opened by a `==> text 2/5 <==` marker.
// Pure; the shapes were read from real Pi sessions (Pi 1.7).

export interface ScriptOutputParts {
  /** What the script printed with console.log, without the tags; empty when it printed nothing. */
  console: string;
  /** The script's own failure message, without Pi's "Script error:" line and its list of earlier calls. */
  error: string | null;
  /** What the script returned, one entry per `==>` part (one entry when it returned a single value). */
  results: string[];
}

const CONSOLE = /<console_output>\n?([\s\S]*?)\n?<\/console_output>\n?/g;
/** Pi's list after a failure: the calls list already says each one's status. */
const EARLIER_CALLS = /\n*Tool calls made before the failure[^\n]*\n?/;
const PART = /^==> \w+ \d+\/\d+ <==$/m;

export function scriptOutputParts(text: string): ScriptOutputParts {
  const logged: string[] = [];
  // A console block cut off by the output bound has no closing tag: everything after its opening is still the log.
  let rest = text.replace(CONSOLE, (_, inner: string) => {
    logged.push(inner);
    return "";
  });
  const open = rest.indexOf("<console_output>");
  if (open >= 0) {
    logged.push(rest.slice(open + "<console_output>".length).replace(/^\n/, ""));
    rest = rest.slice(0, open);
  }
  let error: string | null = null;
  const failure = /^\s*Script error:[ \t]*\n?/.exec(rest);
  if (failure) {
    error = rest.slice(failure[0].length).replace(EARLIER_CALLS, "").trim() || null;
    rest = "";
  }
  const results = rest
    .split(PART)
    .map((part) => part.replace(/^\n+/, "").replace(/\n+$/, ""))
    .filter((part) => part.trim() !== "");
  return { console: logged.join("\n").replace(/\n+$/, ""), error, results };
}
