// The one client picker shared by the launcher (crates/awui-cli's
// client_command, which never imports the server) and any surface that reads an
// awui command line. Which client a command line asks for: the binary linked as
// `atui` (every argument), `awui tui …`, `awui tern …`, or `--tern` anywhere.
// Null runs something else (the server, a subcommand).
/** A terminal client: the native atui, or the Tern client. */
export type Client = "atui" | "tern";

/** Which client a command line asks for, and the arguments it keeps. */
export function clientCommand(args: string[], argv0: string): { client: Client; args: string[] } | null {
  if (argv0.replace(/\.exe$/i, "").endsWith("atui")) return { client: "atui", args };
  if (args[0] === "tui") return { client: "atui", args: args.slice(1) };
  if (args[0] === "tern") return { client: "tern", args: args.slice(1) };
  if (args.includes("--tern")) return { client: "tern", args: args.filter((a) => a !== "--tern") };
  return null;
}
