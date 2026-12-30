// Deterministic in-process harness for tests and UI development. It never
// touches the network or a model. Prompt text selects scripted behaviour:
//   "tool"  run a fake tool          "ask"   raise a confirm request first
//   "skillcall" load the named DSH skill and its instructions (its real argument/result shapes)
//   "askexpiry" raise a confirm that already expires (for the routine-approval sweep)
//   "asktimeout" raise a confirm that expires through a real dialog timer in 200 ms
//   "fail"  end with an error        "slow"  stream many chunks (about 5 s; "slow and long" twice that)
//   "silent" end with an empty answer (a run with nothing to report)
//   "quietrun" answer "QUIET: …" (a run that says in words that it has nothing to report)
//   "big"   produce oversized tool output    "edit"  edit a file (src/app.ts)
//   "bloat" pad the session to about two thirds of the context window
//   "quiz"  ask a multiple-choice question (omp's style; "quiz described": Claude Code's)
//   "formquestion"  ask one whole HTML form, as omp 19.1's ask tool does, and reply with its data
//   "sudo"  ask for a masked one-string password, as Hermes's sudo prompt does
//   "wait"  report a provider wait on the harness's status line for 1.5 s ("wait long" for 6 s, to look at it)
//   "planned" hand a ten-step plan over for review (an ExitPlanMode call)
//   "ratelimit" stop on a usage limit that resets in an hour
//   "interleaved" reply, run a command, then answer (a reply between tool calls)
//   "afterreply" the answer first, then a tool call after it
//   "unfinished" a call whose result never comes; the run settles with it open
//   "brieffail", "briefslow", "briefask", "brieflong" in a chat that is handed off with a model-written briefing: the
//              writer (which reads the chat as a record) errors, never answers until stopped, stops to ask for an
//              approval, or writes 40 000 characters
//   "prfail", "prshape" in a chat whose pull request is written by the agent (the GitHub panel): the writer errors, or
//              answers without the TITLE/BODY shape
//   "/compact slow" a compaction held for three seconds (any other compaction takes a quarter second)
//   "halfdone" a command that streams some output and then waits for a stop, so the stop closes it with output
//   "stopstuck" a call left open, and a stop the harness takes but never settles (until the chat closes)
//   "midcompact" compact the context inside the run, then carry on
//   "contended" refuse a prompt because a run is going (pi's "already processing")
//   "ticking" run a command whose output arrives a line at a time
//   "testrun" run a command that prints a Vitest summary with one failing test
//   "bgjob" leave a test suite running in the background (omp's shapes): a wait streams its widget, then it reports done
//   "orphantask" a task job spawns (omp's shapes) and nothing ever reports it: the run settles with it running
//   "orphanshell" a backgrounded shell whose async-result never arrives: its job stays running on the file
//   "e2eprogress" run a Playwright suite whose line reporter prints its progress a test at a time, one failing
//   "buildprogress" run a cargo build redrawing its bar as a terminal does, then a Bun test run, which never says its total
//   "manycalls" twelve quick reads in a row (a run long enough to fold)
//   "toolfail" a command call that fails (port in use), then the run carries on
//   "oddresult" a command whose result no built-in parser reads (three scenarios, one broken): the tool cards' model
//              reads it when Settings → Tool cards is on, and this harness answers that question too
//   "longlog"  a command call that prints forty lines, past the framed call's cap
//   "imagecall" a read of a picture, whose result carries an image block
//   "todolist" a rpiv-todo `todo` call whose result carries the whole numbered list (the status stack's source);
//   "todolist tail" ends it on the row in progress, "todolist finished" on a done one (the dock card's last row)
//   "alignexamples" repeated short/long/failed calls with interspersed thoughts, for row-geometry evidence
//   "widethought" a call, thinking shaped like narration with a code line wider than the column, another call
//   "labeledthought" a call, thinking with one labelled fence and one without, another call (a thought's code header)
//   "codethought" a call, thinking whose first line carries inline code, another call (the folded preview's code chips)
//   "codemode" a Pi codemode script, sent as Pi's own wire events through the Pi normalizer: four calls from inside
//              it (one fails, one is cut off with the script), a console log and two returned values
//   "evalcells" three omp eval cells, as omp 19.8 sends them: a titled Python one drafting a commit, an untitled one that
//              shows a file's hunks and commits, and a titled JavaScript one whose browser step fails
//   "tailthought" a call, then a thought as the run's last word (the card's tail is a collapsed thought row)
//   "moaref" a MoA turn's reference advice as Markdown notice folds, and its status line
//   "jobend" background tasks that end between calls (one well, one failed), and a plain warning among them
//   "noticefold" a reply, an extension's notice, then a second reply (a tool-less stretch between replies)
//   "delegate" delegate a task through the real orchestration endpoint, then wait for it (a child chat appears);
//              with "slow" the child runs the slow script, with "askchild" it waits on a question, so a
//              running row can be cancelled, and with "worktree" it works in its own managed checkout and
//              edits a file, so its patch can be reviewed
//   "unsafe" a real write to unsafe-outside.ts in the project root, which a delegated child's write scope refuses
//   "desktop" a write to a file outside the project (the row's path cannot be opened)
//   "mermaidflow" answer with one complete mermaid flowchart fence, in small chunks (a diagram that grows)
//   "mermaidwide" a flowchart wider than its card: zoom, pan and reset through Pele's controls
//   "mermaidtypes" sequence, state, class and pie fences, so lazy diagram families load in one answer
//   "mermaidbad" the same, with text Pele cannot draw: the source and a quiet note instead of a diagram
//
// Board rooms drive this adapter through the real server. A Board invocation is
// recognised by the prompt envelope's "## Current request" section, and its
// those words pick the scenario:
//   "consult"       the whole answer is a valid control document for the first permitted consultant
//   "consult-bad"   the same, with trailing prose after the envelope
//   "consult-unknown" targets a handle the room does not have
//   "consult-self"  targets the bot's own handle
//   "consult-dup"   asks the same question twice in one document
//   "consult-slow"  a consultant that streams slowly (Stop and wall-clock tests)
//   "consult-fail"  a consultant whose run fails
//   "consult-ask"   a consultant whose harness raises a confirm request
//   "roomtwice"     a short answer naming the bot, so two addressed bots differ
//   "roomwork"      a thought, a rendered page, a read and a command, then a reply with its own thinking (a run as a chat turn)
//   "priced"        every call is priced ($0.014 each), so a turn's spend shows (atui's Σ line)
//   "nextup"        the model suggests a next prompt once the run is over ("nextup long": one that wraps)
//   "usagevary"     different token counts per model, and a null cost for fake/slow
import { randomUUID } from "node:crypto";
import { promises as fs } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  asHarnessId,
  type ChatConfig,
  type ChatItem,
  type ConfigPatch,
  type ContextUsage,
  type BranchInfo,
  type HarnessCapabilities,
  type ImageAttachment,
  type InteractionAnswer,
  type InteractionFormData,
  type ModelInfo,
  type PermissionModeInfo,
  type SlashCommand,
  type TodoItem,
  type ToolKind,
  type ToolResultFacts,
} from "../../shared/protocol.js";
import { commandOutputEvents, extensionMessage, forkCutIndex, historyToItems, isObj, normalizeAgentEvent, piTodos, usageEntries } from "./agent-events.js";
import { rememberImage } from "../image-store.js";
import { jobReports } from "./jobs.js";
import { RENDER_MARKER } from "./render-token.js";
import { seedTranscript, toolRecordText, WRITER_PROMPT_OPENING, type HandoffSeed } from "./handoff.js";
import { PROGRESS_SYSTEM, READ_SYSTEM } from "../normalizer/reader.js";
import { PR_WRITER_OPENING } from "../pr-writer.js";
import type {
  HarnessAdapter,
  HarnessDiscovery,
  HarnessEvent,
  HarnessEventListener,
  HarnessUsage,
  LiveChat,
  NativeSessionSummary,
  OpenChatRequest,
  RecentNativeSession,
  UsageEntry,
} from "./types.js";
import { ENVELOPE_BEGIN as CONSULT_MARKER_BEGIN, ENVELOPE_END as CONSULT_MARKER_END, memoryBlockOf, visibleOfEnvelope } from "../envelope.js";
import { CONSULT_RESULTS_MARKER } from "../boards/consult.js";
import { DialogTracker, EventHub } from "./event-hub.js";
interface FakeCall {
  name: string;
  args: Record<string, unknown>;
  output: string;
  details?: Record<string, unknown>;
  /** The output as it arrives while the call runs, one update per entry (else one "partial output…"). */
  updates?: string[];
  /** The partial result's details with each update (omp's wait streams its jobs this way). */
  updateDetails?: Array<Record<string, unknown>>;
  /** The call failed: its result is an error. */
  isError?: boolean;
  /** What the adapter states about the result, which the fold must prefer over `details`. */
  facts?: ToolResultFacts;
  /** What the adapter says the call is. */
  toolKind?: ToolKind;
  /** Pictures in the result (a read of a screenshot), as Pi-family content blocks send them. */
  images?: Array<{ mimeType: string; data: string }>;
}

/** A 96×64 gradient, base64: what a read of a picture returns, so a row can show one without a file on disk. */
const FAKE_PICTURE =
  "iVBORw0KGgoAAAANSUhEUgAAAGAAAABACAIAAABqVuVZAAABgElEQVR42u2axU4YYRRGZ+aJkOL2oS1awV36DoXiTgvF3d2l" +
  "r8i9DU0Ii9mwm5zkZJJvezM5OYs/StEPI1X9RpoG0vQz3Rn84AxlaNjI1EiWM5qtMSNH40auJnI1medM5WuqQNMFmil0Zouc" +
  "OemXUazfRonmS7RQqoUy/THKtViupQpn+aOz8kmrRqXWqpz1am0YNdo0arVVq+06Z+ezs/tFe1+d/W/OQb0OjQYdGY06btRJ" +
  "k06adWq06KxF563ORZtz2a4ro0PXRqduunRrdOvO6NF9jx56ncc+5+m7/kZBGARh+P8bMt/MiHPEz4hzxM+Ic8TPiHPETySN" +
  "pN8r6SgIovAfwasv82UiaSSNpJE0JU1JI+kES5reiZ1IGkkjaSRNSVPSSDrBkqZ3YieSRtJIGklT0pQ0kk6wpOmd2ImkkTSS" +
  "RtKUNCWNpBMsaXondiJpJI2kkTQlTUkjad5J806anwVJI2kkTUlT0kiad9K8k2YiaSSNpClpShpJJ2I+A0OQky/bHAHCAAAA" +
  "AElFTkSuQmCC";

/** The form a `formquestion` prompt asks: a checkbox group, text, and a bounded number. */
export const FAKE_FORM_HTML = `<form>
<p><b>Which models are safe to delete?</b> Ticked files are the evidence-backed tier.</p>
<fieldset>
<legend>Tier 1 — evidence says dead</legend>
<label><input type="checkbox" name="t1" value="mirai" checked> <code>qwen3.8-s/</code> 11.3 GiB</label>
<label><input type="checkbox" name="t1" value="lfm" checked> <code>LFM2.5-24B</code> 13.5 GiB</label>
<label><input type="checkbox" name="t1" value="bonsai"> <code>bonsai/</code> 39.0 GiB</label>
</fieldset>
<label>Notes <input type="text" name="notes" placeholder="Optional"></label>
<label>Count <input type="number" name="count" min="1" max="10" value="2"></label>
</form>`;

const FAKE_MODELS: ModelInfo[] = [
  { key: "fake/echo", provider: "fake", id: "echo", name: "Fake Echo", reasoning: true, vision: true, levels: ["low", "high"] },
  { key: "fake/slow", provider: "fake", id: "slow", name: "Fake Slow", reasoning: false },
  { key: "acme/gpt-5.5", provider: "acme", id: "gpt-5.5", name: "GPT-5.5", reasoning: true, levels: ["minimal", "low", "medium", "high", "xhigh"] },
  { key: "acme/gpt-5.5-mini", provider: "acme", id: "gpt-5.5-mini", name: "GPT-5.5 Mini" },
  { key: "zeta/glm-5.3-flash", provider: "zeta", id: "glm-5.3-flash", name: "GLM-5.3-Flash", reasoning: true, vision: false, levels: ["low", "high", "max"] },
];
const FAKE_THINKING = ["off", "low", "high"];

/** Narration between calls, as a reasoning model writes it: a numbered list, code spans, and a fenced line far wider than any column. */
/** The fake codemode script's source: a purpose comment, then more lines than the body shows folded. */
const CODEMODE_SOURCE = [
  "// Find where the session list is sorted, then check its tests",
  "const hits = await tools.grep({ pattern: \"sortSessions\", path: \"src\" });",
  "console.log(`matches: ${hits.length}`);",
  "const source = await tools.read({ path: \"src/web/session-order.ts\" });",
  "const spec = await tools.read({ path: \"tests/unit/session-order.test.ts\" });",
  "const run = await tools.bash({ command: \"npx vitest run tests/unit/session-order.test.ts\" });",
  "const lines = source.split(\"\\n\").length;",
  "const cases = (spec.match(/\\bit\\(/g) ?? []).length;",
  "if (cases === 0) {",
  "  throw new Error(\"no tests\");",
  "}",
  "const summary = { lines, cases, passed: run.includes(\"passed\") };",
  "return [summary, \"done\"];",
].join("\n");

/** What omp 19.8's `commit` prints for the fake's change, and the value `print(result)` shows, read from real sessions. */
const EVAL_FILES = (mark: string) => [`  ${mark} package-lock.json  +131 −131  [unrecorded]`, `  ${mark} src/app.ts  +3 −1  [Main]`, `  ${mark} src/notes.md  +2  [unrecorded]`];
const EVAL_COMMIT = { sha: "c9a84f17c7fcc526d611bf669ba2b081ac673a1e", subject: "fix: listen on the configured port", paths: ["package-lock.json", "src/app.ts", "src/notes.md"], indexNotes: [] };
const EVAL_COMMIT_PRINTED = "{'sha': 'c9a84f17c7fcc526d611bf669ba2b081ac673a1e', 'subject': 'fix: listen on the configured port', 'paths': ['package-lock.json', 'src/app.ts', 'src/notes.md'], 'indexNotes': []}";
/** The Rust fake plays the same cells, from crates/awui-harness/src/fake-eval-cells.json (omp-eval-cells.test.ts keeps the two alike). */
export const EVAL_CELLS = [
  {
    args: { language: "py", title: "Draft selective commit", code: "d = await commit.draft()\nawait d.show()" },
    language: "python",
    steps: [{ op: "commit", detail: "commit.draft()" }, { op: "commit", detail: "commit.show()" }],
    output: ["HEAD 0427c82824 on main · scope: Main (still running: Main)", "Selected: nothing", "Unrecorded: 3 path(s) changed by other programs or by hand; take(path) the ones your commands produced.", ...EVAL_FILES("·")].join("\n"),
  },
  {
    args: { language: "py", code: "# d is still the draft from the cell before\nawait d.take(\"**\")\nawait d.show(\"src/app.ts\")\nawait d.show(\"src/notes.md\")\nresult = await d.commit(\"fix: listen on the configured port\")\nprint(result)" },
    language: "python",
    steps: [{ op: "commit", detail: "commit.take(**)" }, { op: "commit", detail: "commit.show()" }, { op: "commit", detail: "commit.show()" }, { op: "commit", detail: 'commit.commit("fix: listen on the configured port")' }],
    output: [
      "Selected 267 change line(s).", "HEAD 0427c82824 on main · scope: Main (still running: Main)", "Selected:", ...EVAL_FILES("✓"),
      "src/app.ts  +3 −1 of +3 −1 selected", "@@ -2,1 +2,1 @@  hunk 1", "  1a ✓ Main", "    -const port = 3000;", "    +const port = Number(process.env.PORT ?? 3000);", "@@ -5,0 +6,2 @@  hunk 2", "  2a ✓ Main", "    +", "    +log(`listening on ${port}`);",
      "src/notes.md  +1 of +2 selected", "@@ -1,0 +2,2 @@  hunk 1", "  1a ✓ unrecorded", "    +- the port comes from PORT", "  1b · unrecorded", "    +- a line someone else wrote",
      "[main c9a84f17c7] fix: listen on the configured port", "3 path(s): package-lock.json, src/app.ts, src/notes.md", "", EVAL_COMMIT_PRINTED,
    ].join("\n"),
    views: [{ text: EVAL_COMMIT_PRINTED, view: { kind: "json", value: EVAL_COMMIT } }],
  },
  {
    args: { language: "js", title: "Check the page", code: "const app = await browser.open(\"http://127.0.0.1:5173/\");\nconsole.log(await app.title());\nawait app.click(\"role/button[name=\\\"Save\\\"]\");" },
    language: "js",
    steps: [{ op: "browser", detail: "open app http://127.0.0.1:5173/" }, { op: "browser", detail: "app.title()" }, { op: "browser", error: "No element matches role/button[name=\"Save\"]" }],
    output: "awui\nToolError: No element matches role/button[name=\"Save\"]\n    at click (browser-run.js:3:11)\n\nCommand exited with code 1",
    isError: true,
  },
];

/** Deterministic long model and job metadata for the test-only `fake-overflow` adapter. */
const LONG_MODEL_KEY = "local/very-long-reasoning-model-with-cutting-edge-capabilities-and-safety-guardrails";
export const FAKE_LONG_MODEL: ModelInfo = { key: LONG_MODEL_KEY, provider: "local/very-long-reasoning-model-with-cutting-edge-capabilities-and-safety-guardrails", id: LONG_MODEL_KEY, name: "A deliberately long reasoning model name", providerName: "https://models.internal.example/very/deep/catalog/provider-with-many/matching-names", reasoning: true, levels: ["low", "high"] };

/** Extremely long job metadata: unbroken provider ids and counters stress a narrow card's text boxes. */
const LONG_JOB_ID = "workspace-with-unusually-long-checksum-0123456789abcdef0123456789abcdef0123456789abcdef";

const WIDE_THOUGHT = [
  "Key findings:",
  "",
  "1. The sound card symlink goes through the **USB interface** `5-1.1:1.1`, not the device. The interface has no `product` / `idVendor`, so `ATTRS{product}` walks up to the parent.",
  "2. udev sets `ID_MODEL=ACCENTUM_Plus`, derived from the USB product string; `ID_MODEL_ENC=ACCENTUM\\x20Plus` is its encoded form.",
  "",
  "```",
  `SUBSYSTEM=="sound", KERNEL=="card*", ENV{ID_USB_MODEL}=="ACCENTUM_Plus", RUN+="${"/run/current-system/sw/bin/amixer -c %n sset PCM 0dB ".repeat(4)}"`,
  "```",
  "",
  "Which is better? Both match by name; combine them for robustness.",
].join("\n");
/** Thinking with one labelled fence and one without: a thought's code block has to show a language it has and no header when it has none. */
const FENCED_THOUGHT = [
  "Comparing the two definitions:",
  "",
  "```nix",
  "services.udev.extraRules = ''",
  '  SUBSYSTEM=="sound", KERNEL=="card*", ENV{ID_MODEL}=="ACCENTUM_Plus"',
  "'';",
  "```",
  "",
  "The rule on its own says the same:",
  "",
  "```",
  'SUBSYSTEM=="sound", KERNEL=="card*", ENV{ID_MODEL}=="ACCENTUM_Plus"',
  "```",
  "",
  "Either form works.",
].join("\n");
const FAKE_PERMISSION_MODES: PermissionModeInfo[] = [
  { id: "default", label: "Ask first", description: "Asks before edits and commands", isDefault: true },
  { id: "acceptEdits", label: "Accept edits", description: "Edits files without asking; asks before commands" },
  { id: "bypass", label: "Bypass", description: "Runs everything without asking", caution: true },
];

const OVERFLOW_MODELS = [...FAKE_MODELS, FAKE_LONG_MODEL];
const OVERFLOW_PERMISSION_MODES: PermissionModeInfo[] = [
  { id: "default", label: "Read only", description: "Reads and searches; asks before any command, and edits are refused", isDefault: true },
  { id: "long", label: "Long descriptive choice label supplied by a harness with deliberately lengthy words", description: "Reads and searches; asks before any command, and edits are refused" },
  ...FAKE_PERMISSION_MODES,
];

interface FakeSession {
  nativeId: string;
  cwd: string;
  title: string;
  messages: unknown[];
  /** What a compaction took out of `messages`, as a session file still holds it. */
  earlier?: unknown[];
  /** The paths an edit or a retry left behind, oldest first: each is a whole message list as it stood before the rewind. */
  branches?: unknown[][];
  updatedAt: Date;
  /** The per-child auth-account slot used for tests of native pin behavior. */
  pinAccount?: (index: number) => Promise<void>;
  /** Accepted model and thinking level left on the session like a real harness's file. */
  savedConfig?: { model: string; thinkingLevel: string };
}

export interface FakeAdapterOptions {
  id?: string;
  displayName?: string;
  /** Delay between streamed chunks. */
  chunkDelayMs?: number;
  /** How long resuming a session takes to "start the harness" (the real ones take 0.4–3 s). */
  resumeDelayMs?: number;
  /** How long a stop takes to bite while a run is going: a harness that refuses to stop promptly. */
  stopDelayMs?: number;
  /** A new chat learns its session id only once its first prompt is in, as Hermes does (a chat's own `session` event). */
  lateSessionId?: boolean;
  /** How long renaming a session takes (a real harness writes a file or asks its server): a test stops a handoff while it waits. */
  renameDelayMs?: number;
  /** How long closing a live chat takes: a test makes a close slow and watches a reopen wait for it. */
  disposeDelayMs?: number;
  /** Refuse every dispose call, for a test of a failed close. */
  disposeFails?: boolean;
  /** How a fake idle-resume check or wake misbehaves: refuse, report a missing session, or open a wrong session. */
  parkFailure?: "fail" | "missing" | "wrong";
  /** A read-only surface (the Awui stand-in): the writing scripts answer with a refusal and never touch the workspace. */
  /** A read-only surface (the Awui stand-in): the writing scripts answer with a refusal and never touch the workspace. */
  refuseWrites?: boolean;
  /** Modes the fake offers (default: ask/accept edits/bypass); a plan/read-only test sets its real wire names. */
  permissionModes?: PermissionModeInfo[];
  capabilities?: Partial<HarnessCapabilities>;
  /** Add long catalog metadata only to the test-only `fake-overflow` adapter. */
  overflow?: boolean;
}

class Aborted extends Error {}

/** The board envelope's current-request section, or null for an ordinary chat prompt. */
function boardTask(text: string): string | null {
  const marker = "## Current request\n";
  const at = text.indexOf(marker);
  if (at < 0) return null;
  const rest = text.slice(at + marker.length);
  const end = rest.indexOf("\n\n## ");
  return (end >= 0 ? rest.slice(0, end) : rest).trim();
}

/** The fields the board envelope carries for this bot. */
function boardIdentity(text: string): { name: string; handle: string; permitted: string[] } {
  const name = /^Name: (.+)$/m.exec(text)?.[1]?.trim() ?? "Fake";
  const handle = /^Handle: (.+)$/m.exec(text)?.[1]?.trim() ?? "fake";
  const permitted = [...text.matchAll(/^- @([A-Za-z0-9_-]+) \(/gm)].map((match) => match[1] ?? "").filter((value) => value.length > 0);
  return { name, handle, permitted };
}

export class FakeAdapter implements HarnessAdapter {
  readonly id;
  readonly displayName;
  readonly cliCommand = "fake";
  readonly capabilities: HarnessCapabilities;
  readonly sessions = new Map<string, FakeSession>();
  private readonly chunkDelayMs: number;
  private readonly resumeDelayMs: number;
  private readonly stopDelayMs: number;
  private readonly lateSessionId: boolean;
  private readonly renameDelayMs: number;
  private readonly disposeDelayMs: number;
  private readonly disposeFails: boolean;
  private readonly parkFailure: "fail" | "missing" | "wrong" | undefined;
  private readonly refuseWrites: boolean;
  private readonly modes: PermissionModeInfo[];
  private readonly overflow: boolean;
  constructor(options: FakeAdapterOptions = {}) {
    this.overflow = options.overflow === true;
    this.modes = options.permissionModes ?? (this.overflow ? OVERFLOW_PERMISSION_MODES : FAKE_PERMISSION_MODES);
    this.resumeDelayMs = options.resumeDelayMs ?? 0;
    this.stopDelayMs = options.stopDelayMs ?? 0;
    this.lateSessionId = options.lateSessionId === true;
    this.renameDelayMs = options.renameDelayMs ?? 0;
    this.disposeDelayMs = options.disposeDelayMs ?? 0;
    this.disposeFails = options.disposeFails === true;
    this.parkFailure = options.parkFailure;
    this.refuseWrites = options.refuseWrites === true;
    this.id = asHarnessId(options.id ?? "fake");
    this.displayName = options.displayName ?? "Fake";
    this.chunkDelayMs = options.chunkDelayMs ?? 15;
    this.capabilities = {
      supportsSteer: true,
      supportsFollowUp: true,
      supportsThinkingLevel: true,
      supportsCompact: true,
      supportsExtensions: true,
      supportsInteractiveRequests: true,
      supportsRename: true,
      supportsModelSelection: true,
      supportsFork: true,
      supportsBranches: true,
      supportsHandoff: true,
      supportsRewind: true,
      supportsHtmlRender: true,
      supportsQueueEdit: true,
      supportsPermissionMode: true,
      supportsReadOnlyOpen: true,
      supportsResumeCommand: true,
      readOnlyHarness: false,
      supportsAccountSelection: false,
      jobsSurviveRestart: false,
      supportsProjectFolders: true,
      webOnly: false,
      ...options.capabilities,
    };
  }

  async discover(): Promise<HarnessDiscovery> {
    return { available: true, version: "fake-1", warnings: [], overrides: {} };
  }

  workspaceProblem(): string | null {
    return null;
  }

  async resolveAgentDir(): Promise<string> {
    return "/nonexistent/fake-agent";
  }

  async resolveSessionDir(cwd: string): Promise<string> {
    return `/nonexistent/fake-sessions${cwd}`;
  }

  async listModels(): Promise<ModelInfo[]> {
    return this.overflow ? OVERFLOW_MODELS : FAKE_MODELS;
  }

  async listThinkingLevels(): Promise<string[]> {
    return FAKE_THINKING;
  }

  async listPermissionModes(): Promise<PermissionModeInfo[]> {
    return this.capabilities.supportsPermissionMode ? this.modes : [];
  }

  /** A chat starts on the first model and the lowest thinking level, so the start screen names it. */
  async defaultModel(): Promise<{ model: string; thinkingLevel: string | null } | null> {
    return { model: "fake/echo", thinkingLevel: "low" };
  }

  async listSessions(cwd: string): Promise<NativeSessionSummary[]> {
    return [...this.sessions.values()]
      .filter((s) => s.cwd === cwd && s.messages.length > 0)
      .sort((a, b) => b.updatedAt.getTime() - a.updatedAt.getTime())
      .map((s) => ({
        nativeId: s.nativeId,
        title: s.title,
        updatedAt: s.updatedAt,
        messageCount: s.messages.length,
      }));
  }

  async listRecentSessions(limit: number): Promise<RecentNativeSession[]> {
    return [...this.sessions.values()]
      .filter((s) => s.messages.length > 0)
      .sort((a, b) => b.updatedAt.getTime() - a.updatedAt.getTime())
      .slice(0, limit)
      .map((s) => ({ nativeId: s.nativeId, cwd: s.cwd, title: s.title, updatedAt: s.updatedAt, messageCount: s.messages.length }));
  }

  /** Copy the messages of the first `throughTurns` user turns into a new in-memory session. */
  async forkSession(req: { cwd: string; nativeId: string; throughTurns: number }): Promise<{ nativeId: string }> {
    const source = this.sessions.get(req.nativeId);
    if (!source || source.cwd !== req.cwd) throw new Error("Unknown session");
    const nativeId = randomUUID();
    this.sessions.set(nativeId, {
      nativeId,
      cwd: source.cwd,
      title: source.title,
      messages: source.messages.slice(0, forkCutIndex(source.messages, req.throughTurns)),
      updatedAt: new Date(),
    });
    return { nativeId };
  }

  /** The session's paths: the one it is on, then what rewinds left behind (newest first), as a Pi-family file would list them. */
  async listBranches(req: { cwd: string; nativeId: string }): Promise<BranchInfo[] | null> {
    const source = this.sessions.get(req.nativeId);
    if (!source || source.cwd !== req.cwd) return null;
    const users = (messages: unknown[]) => messages.filter((m) => (m as { role?: unknown }).role === "user");
    const prompts = (messages: unknown[]) => users(messages).map((m) => String((m as { content?: unknown }).content ?? ""));
    /** How the reply after user turn `turn` (0-based) opens, and when the path's last message was written. */
    const replyAfter = (messages: unknown[], turn: number): { answer?: string; at?: number } => {
      const from = messages.indexOf(users(messages)[turn]);
      const reply = messages.slice(from + 1).find((m) => (m as { role?: unknown }).role === "assistant" && Array.isArray((m as { content?: unknown }).content)) as { content: Array<{ type?: string; text?: string }> } | undefined;
      const text = (reply?.content ?? []).map((part) => (part.type === "text" ? part.text ?? "" : "")).join(" ").replace(/\s+/g, " ").trim();
      const at = (messages[messages.length - 1] as { timestamp?: unknown } | undefined)?.timestamp;
      return { ...(text ? { answer: text.slice(0, 120) } : {}), ...(typeof at === "number" ? { at } : {}) };
    };
    const active = prompts(source.messages);
    const out: BranchInfo[] = [{ leafId: "active", active: true, turns: active.length, shared: active.length, prompt: active[active.length - 1] ?? "", ...replyAfter(source.messages, active.length - 1) }];
    (source.branches ?? []).forEach((messages, index) => {
      const mine = prompts(messages);
      let shared = 0;
      while (shared < mine.length && mine[shared] === active[shared]) shared += 1;
      const telling = shared >= mine.length ? mine.length - 1 : shared;
      out.splice(1, 0, { leafId: `alt-${index}`, active: false, turns: mine.length, shared, prompt: mine[telling] ?? "", ...replyAfter(messages, telling) });
    });
    return out;
  }

  /** A new in-memory session holding one path of the tree. */
  async forkBranch(req: { cwd: string; nativeId: string; leafId: string }): Promise<{ nativeId: string }> {
    const source = this.sessions.get(req.nativeId);
    if (!source || source.cwd !== req.cwd) throw new Error("Unknown session");
    const alt = /^alt-(\d+)$/.exec(req.leafId)?.[1];
    const messages = alt === undefined ? (req.leafId === "active" ? source.messages : undefined) : source.branches?.[Number(alt)];
    if (!messages) throw new Error("That branch is not in the session");
    const nativeId = randomUUID();
    this.sessions.set(nativeId, { nativeId, cwd: source.cwd, title: source.title, messages: messages.slice(), updatedAt: new Date() });
    return { nativeId };
  }

  /** Fresh in-memory session with the seed's turns recorded as transcript messages. */
  async seedChat(req: { cwd: string; seed: HandoffSeed; readOnly?: boolean }): Promise<LiveChat> {
    const session: FakeSession = { nativeId: randomUUID(), cwd: req.cwd, title: req.seed.title ?? "", messages: [], updatedAt: new Date() };
    this.sessions.set(session.nativeId, session);
    const push = (message: Record<string, unknown>) => {
      session.messages.push({ timestamp: Date.now(), ...message });
    };
    for (const entry of seedTranscript(req.seed)) {
      if (entry.role === "user") {
        const images = (entry.images ?? []).map((image) => ({ type: "image", data: image.data, mimeType: image.mimeType }));
        push({ role: "user", content: images.length > 0 ? [...images, { type: "text", text: entry.text }] : entry.text });
      }
      else if (entry.role === "assistant") {
        const content: unknown[] = [];
        if (entry.thinking) content.push({ type: "thinking", thinking: entry.thinking });
        if (entry.text) content.push({ type: "text", text: entry.text });
        push({ role: "assistant", content, stopReason: "stop" });
      } else {
        const id = randomUUID();
        push({ role: "assistant", content: [{ type: "toolCall", id, name: entry.name, arguments: {} }], stopReason: "toolUse" });
        push({ role: "toolResult", toolCallId: id, toolName: entry.name, content: [{ type: "text", text: toolRecordText(entry) }], isError: false });
      }
    }
    this.seeded.push({ nativeId: session.nativeId, readOnly: req.readOnly === true });
    const live = new FakeLiveChat(session, this.chunkDelayMs, this.capabilities.supportsPermissionMode ? this.modes : [], this.stopDelayMs, undefined, this.capabilities.supportsInteractiveRequests, this.refuseWrites, this.overflow);
    live.disposeDelayMs = this.disposeDelayMs;
    live.disposeFails = this.disposeFails;
    return live;
  }

  /** Like the file-backed harnesses: each call's usage, from the stored session. */
  async readUsage(req: { cwd: string; nativeId: string }): Promise<UsageEntry[] | null> {
    const session = this.sessions.get(req.nativeId);
    if (!session || session.cwd !== req.cwd) return null;
    return usageEntries(session.messages.map((m) => ({ message: m, at: isObj(m) && typeof m.timestamp === "number" ? m.timestamp : 0 })));
  }

  /** Like the file-backed harnesses: the stored transcript, without "starting" anything. */
  async readTranscript(req: { cwd: string; nativeId: string }): Promise<{ items: ChatItem[]; title: string | null } | null> {
    const session = this.sessions.get(req.nativeId);
    if (!session || session.cwd !== req.cwd) return null;
    return { items: historyToItems(session.messages), title: session.title || null };
  }

  async readEarlier(req: { cwd: string; nativeId: string }): Promise<ChatItem[] | null> {
    const session = this.sessions.get(req.nativeId);
    return session?.cwd === req.cwd ? historyToItems(session.earlier ?? []) : null;
  }

  async resumeCommand(req: { cwd: string; nativeId: string }): Promise<string[] | null> {
    const session = this.sessions.get(req.nativeId);
    return session && session.cwd === req.cwd && session.messages.length > 0 ? [this.cliCommand, "--resume", req.nativeId] : null;
  }

  /** What each chat was opened with, for a test: a chat the server drives itself (a handoff's writer) gets no tool env. */
  readonly opened: Array<{ nativeId: string; toolEnv: NodeJS.ProcessEnv | undefined; readOnly: boolean }> = [];

  /** What each resumed session was opened with: `opened` counts the new ones only, so a test can read these apart. */
  readonly resumed: Array<{ nativeId: string; toolEnv: NodeJS.ProcessEnv | undefined; readOnly: boolean }> = [];

  /** What each seeded chat was opened with (a side chat's seed carries read-only); `opened` covers openChat. */
  readonly seeded: Array<{ nativeId: string; readOnly: boolean }> = [];

  async openChat(req: OpenChatRequest): Promise<LiveChat> {
    let session: FakeSession | undefined;
    if (req.resumeNativeId) {
      if (this.resumeDelayMs > 0) await new Promise((r) => setTimeout(r, this.resumeDelayMs));
      session = this.sessions.get(req.resumeNativeId);
      if (this.parkFailure === "missing" || !session || session.cwd !== req.cwd) throw new Error("Unknown session");
      if (this.parkFailure === "wrong") {
        // A harness that opens a different session than requested: wake must refuse, not write.
        session = { ...session, nativeId: `${req.resumeNativeId}-wrong` };
      }
      this.resumed.push({ nativeId: req.resumeNativeId, toolEnv: req.toolEnv, readOnly: req.readOnly === true });
    } else {
      session = { nativeId: randomUUID(), cwd: req.cwd, title: "", messages: [], updatedAt: new Date() };
      this.sessions.set(session.nativeId, session);
      this.opened.push({ nativeId: session.nativeId, toolEnv: req.toolEnv, readOnly: req.readOnly === true });
    }
    const live = new FakeLiveChat(session, this.chunkDelayMs, this.capabilities.supportsPermissionMode ? this.modes : [], this.stopDelayMs, req.toolEnv, this.capabilities.supportsInteractiveRequests, this.refuseWrites, this.overflow);
    if (this.lateSessionId && !req.resumeNativeId) live.withholdSessionId();
    live.renameDelayMs = this.renameDelayMs;
    live.disposeDelayMs = this.disposeDelayMs;
    live.disposeFails = this.disposeFails;
    live.parkFailure = this.parkFailure;
    live.parkCheck = async (cwd) => {
      const saved = this.sessions.get(session?.nativeId ?? "");
      return Boolean(saved && saved.cwd === cwd);
    };
    return live;
  }

  async shutdown(): Promise<void> {}
}

class FakeLiveChat implements LiveChat {
  private listeners = new Set<HarnessEventListener>();
  private running: Promise<void> | null = null;
  private abortController: AbortController | null = null;
  private steering: string[] = [];
  private followUps: string[] = [];
  private pending = new Map<string, (answer: InteractionAnswer | null) => void>();
  /** Whole-form requests' HTML, as omp's ask tool sends it. */
  private forms = new Map<string, string>();
  /** A real harness's own request timer, not the separately parked fake asks. */
  private readonly dialogHub = new EventHub();
  private readonly dialogs = new DialogTracker(this.dialogHub);
  private readonly forwardDialogEvent = (event: HarnessEvent) => this.emit(event);
  private model = "fake/echo";
  private thinkingLevel = "low";
  private permissionMode: string;
  private disposed = false;
  /** Ends a "stopstuck" run, which nothing but closing the chat finishes. */
  private unstick: (() => void) | null = null;

  constructor(
    private readonly session: FakeSession,
    private readonly delayMs: number,
    /** The adapter's modes, whose first is this chat's default. */
    private readonly modes: PermissionModeInfo[],
    /** A stop that waits this long before biting, for the teardown-bound test. */
    private readonly stopDelayMs = 0,
    private readonly toolEnv?: NodeJS.ProcessEnv,
    /** The adapter raises its own permission request before writes (interactive requests). */
    private readonly requests = true,
    /** A read-only surface: the writing scripts refuse instead of writing (the Awui stand-in). */
    private readonly refuseWrites = false,
    private readonly adapterOverflow = false,
  ) {
    this.permissionMode = this.modes[0]?.id ?? "default";
    if (session.savedConfig) {
      this.model = session.savedConfig.model;
      this.thinkingLevel = session.savedConfig.thinkingLevel;
    }
  }

  /** False until the first prompt, for an adapter with `lateSessionId`. */
  private idKnown = true;

  /** The id is announced with the first prompt, not at the open. */
  withholdSessionId(): void {
    this.idKnown = false;
  }

  get nativeId(): string | null {
    return this.idKnown ? this.session.nativeId : null;
  }

  get title(): string | null {
    return this.session.title || null;
  }

  subscribe(listener: HarnessEventListener): () => void {
    // The harness adapters share this hub with DialogTracker: connect on the real
    // subscription too, so its timeout follows the same event path as Pi and omp.
    const detach = this.dialogHub.subscribe(this.forwardDialogEvent);
    this.listeners.add(listener);
    return () => {
      detach();
      this.listeners.delete(listener);
    };
  }

  private emit(event: HarnessEvent): void {
    for (const l of this.listeners) l(event);
  }

  async history(): Promise<ChatItem[]> {
    return historyToItems(this.session.messages);
  }

  /** Tests: a refresh "discovers" one more model. */
  private refreshed = false;

  async refreshModels(): Promise<void> {
    this.refreshed = true;
  }

  async getConfig(): Promise<ChatConfig> {
    return {
      model: this.model,
      thinkingLevel: this.thinkingLevel,
      models: this.refreshed ? [...(this.adapterOverflow ? OVERFLOW_MODELS : FAKE_MODELS), { key: "fake/fresh", provider: "fake", id: "fresh", name: "Fake Fresh" }] : (this.adapterOverflow ? OVERFLOW_MODELS : FAKE_MODELS),
      thinkingLevels: FAKE_THINKING,
      ...(this.modes.length > 0 ? { permissionMode: this.permissionMode, permissionModes: this.modes } : {}),
    };
  }

  /** True when a prompt asked for the "coldcache" scenario: a big session whose prompt cache expired. */
  private get coldCache(): boolean {
    return this.session.messages.some((m) => isObj(m) && m.role === "user" && typeof m.content === "string" && m.content.includes("coldcache"));
  }

  async getContextUsage(): Promise<ContextUsage | null> {
    const categories = [
      { id: "system", label: "System prompt", tokens: 1500 },
      { id: "tools", label: "Tool definitions", tokens: 5200 },
      { id: "messages", label: "Messages", tokens: this.session.messages.length * 850 },
    ];
    // "coldcache": a session as big as the ones the cold-resume hint is for (a Claude model's
    // million-token window), so a browser test can see that hint without waiting out a cache.
    if (this.coldCache) return { tokens: 260_000, window: 1_000_000, percent: 26, categories };
    const tokens = categories.reduce((sum, c) => sum + c.tokens, 0);
    // One model with a window of its own, so a switch has something to show.
    const window = this.model === "fake/slow" ? 50_000 : 100_000;
    return { tokens, window, percent: Math.min(100, (tokens / window) * 100), categories };
  }

  async getUsage(): Promise<HarnessUsage | null> {
    const role = (r: string) => this.session.messages.filter((m) => isObj(m) && m.role === r).length;
    const steps = role("assistant");
    // "coldcache": the prompt cache Claude Code wrote expired half an hour ago.
    if (this.coldCache) {
      const expired = { promptCacheTtlMs: 300_000, promptCacheExpiresAt: Date.now() - 30 * 60_000 };
      return { turns: role("user"), steps, input: steps * 1200, cachedInput: Math.max(0, steps - 1) * 900, cacheWrite: 0, output: steps * 40, cost: null, ...expired };
    }
    // "priced": every call has a price, so a turn's spend can be told from the session's running total.
    if (this.session.messages.some((m) => isObj(m) && m.role === "user" && typeof m.content === "string" && m.content.includes("priced"))) {
      return { turns: role("user"), steps, input: steps * 1200, cachedInput: Math.max(0, steps - 1) * 900, cacheWrite: 0, output: steps * 40, cost: steps * 0.014 };
    }
    // "usagevary" rooms report different counts per model, and one unpriced model, for aggregation and null-cost tests.
    const vary = this.session.messages.some((m) => isObj(m) && m.role === "user" && typeof m.content === "string" && m.content.includes("usagevary"));
    if (vary) {
      return { turns: role("user"), steps, input: steps * 2000, cachedInput: steps * 500, cacheWrite: steps * 100, output: steps * (this.model === "fake/slow" ? 90 : 40), cost: this.model === "fake/slow" ? null : steps * 0.002 };
    }
    return { turns: role("user"), steps, input: steps * 1200, cachedInput: Math.max(0, steps - 1) * 900, cacheWrite: 0, output: steps * 40, cost: null };
  }

  async listCommands(): Promise<SlashCommand[]> {
    return [
      { name: "fake-status", description: "Report the fake harness's status without a model call", source: "builtin" },
      { name: "skill:review", description: "Review the work so far", hint: "[focus]", source: "skill" },
    ];
  }

  async getTodos(): Promise<TodoItem[]> {
    // A scripted `todo` call is read the way Pi's own adapter reads it (its result's details).
    const recorded = piTodos(this.session.messages);
    if (recorded.length > 0) return recorded;
    const wanted = this.session.messages.some((m) => {
      const msg = m as { role?: string; content?: unknown };
      return msg.role === "user" && typeof msg.content === "string" && /\btodo\b/i.test(msg.content);
    });
    const flip = (name: RegExp) => this.session.messages.some((m) => {
      const msg = m as { role?: string; content?: unknown };
      return msg.role === "user" && typeof msg.content === "string" && name.test(msg.content);
    });
    if (flip(/todoflip/)) return [{ text: "Complete the live task", status: flip(/todoflip finish/) ? "completed" : "in_progress" }];
    if (!wanted) return [];
    return [
      { phase: "Plan", text: "Read the code", status: "completed" },
      { phase: "Implement", text: "Ship the change", status: "in_progress" },
      { phase: "Verify", text: "Run the tests", status: "pending" },
    ];
  }

  /** As Hermes does it: the session drops user turn `turn` and what followed, then runs the new prompt. */
  async rewind(turn: number, text: string, images: ImageAttachment[] = []): Promise<void> {
    let seen = 0;
    const cut = this.session.messages.findIndex((m) => (m as { role?: unknown }).role === "user" && ++seen === turn);
    if (cut < 0) throw new Error("That message is no longer in the session");
    (this.session.branches ??= []).push(this.session.messages.slice());
    this.session.messages.splice(cut);
    return this.prompt(text, images);
  }

  async prompt(text: string, images: ImageAttachment[] = []): Promise<void> {
    if (this.disposed) throw new Error("Chat is closed");
    // Like omp's builtins: runs locally, answers with output, no model turn.
    if (text.trim() === "/fake-status") {
      for (const event of commandOutputEvents("/fake-status", "fake status: all good")) this.emit(event);
      this.emit({ type: "settled" });
      return;
    }
    // pi's own refusal while a run is going, verbatim: the run carries on, so this says so.
    if (/\bcontended\b/i.test(text)) {
      this.emit({ type: "busy" });
      throw new Error("Agent is already processing. Specify streamingBehavior ('steer' or 'followUp') to queue the message.");
    }
    if (this.running) throw new Error("Agent is busy");
    this.abortController = new AbortController();
    const signal = this.abortController.signal;
    this.emit({ type: "busy" });
    this.running = this.run(text, signal, images).finally(() => {
      this.running = null;
      this.emit({ type: "settled" });
    });
  }

  private emitQueue(): void {
    this.emit({ type: "queue", queue: { steering: [...this.steering], followUp: [...this.followUps] } });
  }

  async steer(text: string): Promise<void> {
    if (!this.running) throw new Error("Nothing to steer");
    this.steering.push(text);
    this.emitQueue();
  }

  async followUp(text: string): Promise<void> {
    if (!this.running) throw new Error("Nothing to follow");
    this.followUps.push(text);
    this.emitQueue();
  }

  async replaceQueue(queue: { steering: string[]; followUp: string[] }): Promise<void> {
    this.steering = [...queue.steering];
    this.followUps = [...queue.followUp];
    this.emitQueue();
  }

  private stopDelayUsed = false;

  async abort(): Promise<void> {
    // The delay belongs to a harness that refuses to stop promptly; a later dispose must not wait again.
    if (this.stopDelayMs > 0 && this.running && !this.stopDelayUsed) {
      this.stopDelayUsed = true;
      await sleep(this.stopDelayMs);
    }
    this.steering = [];
    this.followUps = [];
    this.emitQueue();
    for (const [id, resolve] of this.pending) {
      this.pending.delete(id);
      resolve(null);
      this.emit({ type: "request_cancelled", requestId: id, outcome: "cancelled" });
    }
    // A run that takes the stop but never reports itself over: only closing the chat ends it.
    if (this.unstick && !this.disposed) return;
    this.abortController?.abort();
    await this.running?.catch(() => undefined);
  }

  async setConfig(patch: ConfigPatch): Promise<void> {
    if (this.running && (patch.model !== undefined || patch.thinkingLevel !== undefined)) throw new Error("Agent is busy");
    if (patch.permissionMode !== undefined) {
      if (this.modes.length === 0 || !this.modes.some((m) => m.id === patch.permissionMode)) throw new Error("Unknown permission mode");
      this.permissionMode = patch.permissionMode;
    }
    if (patch.model !== undefined) {
      // A `local/…` model is one it takes but never lists (a local server's, named by hand): the model picker's custom models.
      if (!(this.adapterOverflow ? OVERFLOW_MODELS : FAKE_MODELS).some((m) => m.key === patch.model) && !patch.model.startsWith("local/")) throw new Error("Unknown model");
      this.model = patch.model;
    }
    if (patch.thinkingLevel !== undefined) {
      if (!FAKE_THINKING.includes(patch.thinkingLevel)) throw new Error("Unknown thinking level");
      this.thinkingLevel = patch.thinkingLevel;
    }
    this.session.savedConfig = { model: this.model, thinkingLevel: this.thinkingLevel };
    this.emit({ type: "config", config: await this.getConfig() });
  }

  /** How long a rename takes, for an adapter with `renameDelayMs`. */
  renameDelayMs = 0;
  /** How long a close takes, for an adapter with `disposeDelayMs`. */
  disposeDelayMs = 0;
  /** Refuse a close, for an adapter with `disposeFails`. */
  disposeFails = false;
  parkFailure: "fail" | "missing" | "wrong" | undefined;
  parkCheck: (cwd: string) => Promise<boolean> = async () => true;

  async rename(name: string): Promise<void> {
    if (this.renameDelayMs > 0) await sleep(this.renameDelayMs);
    this.session.title = name;
    this.emit({ type: "title", title: name });
  }

  /** "nextup" in the last prompt: the model has a next prompt to suggest ("nextup long": one that wraps). */
  async suggestPrompt(): Promise<string | null> {
    const last = this.session.messages.findLast((m) => isObj(m) && m.role === "user" && typeof m.content === "string") as { content: string } | undefined;
    if (!last || !/\bnextup\b/i.test(last.content)) return null;
    return /\bnextup long\b/i.test(last.content) ? "Good, now add a test for the empty case too, run the whole suite, and commit it if everything passes" : "Yes, run the tests and commit it";
  }

  async compact(instructions?: string): Promise<void> {
    if (this.running) throw new Error("Agent is busy");
    this.emit({ type: "compacting", active: true });
    // A real compaction takes a while. Three chunks (45 ms) is a flicker no one can
    // see or assert; hold it long enough that the status is a state, not a frame.
    // `/compact slow` holds it for seconds, for a test that opens a panel while it runs:
    // a quarter second is gone before a busy machine has drawn the click.
    await sleep(/\bslow\b/i.test(instructions ?? "") ? 3000 : Math.max(250, this.delayMs * 3));
    this.session.earlier = [...(this.session.earlier ?? []), ...this.session.messages];
    this.session.messages = [{ role: "compactionSummary", summary: "fake", tokensBefore: 0 }];
    this.emit({ type: "compacting", active: false });
    this.emit({ type: "notice", level: "info", text: "Compacted conversation" });
  }

  answer(requestId: string, answer: InteractionAnswer): boolean {
    if (this.dialogs.answer(requestId, answer)) return true;
    const resolve = this.pending.get(requestId);
    if (!resolve) return false;
    this.pending.delete(requestId);
    this.forms.delete(requestId);
    resolve(answer);
    return true;
  }

  formHtml(requestId: string): string | undefined {
    return this.forms.get(requestId);
  }

  async canPark(cwd: string): Promise<boolean> {
    if (this.parkFailure === "fail") return false;
    if (this.parkFailure === "missing") return false;
    if (this.running !== null || this.queueNonEmpty() || this.pending.size > 0 || this.dialogs.size > 0) return false;
    return this.parkCheck(cwd);
  }

  private queueNonEmpty(): boolean {
    return this.steering.length > 0 || this.followUps.length > 0;
  }

  async dispose(): Promise<void> {
    if (this.disposeDelayMs > 0) await sleep(this.disposeDelayMs);
    if (this.disposeFails) throw new Error("dispose failed");
    this.disposed = true;
    this.unstick?.();
    this.unstick = null;
    await this.abort();
    this.dialogs.cancelAll();
    this.listeners.clear();
    this.dialogHub.clear();
  }

  // ---- scripted run ------------------------------------------------------

  private async pause(signal: AbortSignal, factor = 1): Promise<void> {
    if (signal.aborted) throw new Aborted();
    await sleep(this.delayMs * factor);
    if (signal.aborted) throw new Aborted();
  }

  private async run(firstText: string, signal: AbortSignal, firstImages: ImageAttachment[]): Promise<void> {
    let text: string | undefined = firstText;
    let images = firstImages;
    while (text !== undefined) {
      await this.turn(text, signal, images);
      images = [];
      text = this.followUps.shift();
      if (text !== undefined) this.emitQueue();
    }
  }

  private async turn(text: string, signal: AbortSignal, attached: ImageAttachment[] = []): Promise<void> {
    const imageCount = attached.length;
    if (!this.idKnown) {
      this.idKnown = true;
      this.emit({ type: "session", nativeId: this.session.nativeId });
    }
    // Kept in the session like Pi keeps them, so a reload shows them again; the live echo, like most harnesses, is a count.
    const images = attached.map((i) => ({ type: "image", data: i.data, mimeType: i.mimeType }));
    this.record({ role: "user", content: imageCount ? [{ type: "text", text }, ...images] : text });
    this.emit({ type: "user_message", text, ...(imageCount ? { imageCount } : {}) });
    if (!this.session.title) {
      this.session.title = text.slice(0, 60);
      this.emit({ type: "title", title: this.session.title });
    }
    // Recalled notes are context, not the request: a word in one must not pick a script.
    text = text.replace(memoryBlockOf(text) ?? "", "").trimEnd();
    const task = boardTask(text);
    if (task !== null) {
      await this.boardTurn(task, text, signal);
      return;
    }
    // A handoff's briefing writer: its request carries the whole record, whose words must not run the scripts below.
    if (text.startsWith(WRITER_PROMPT_OPENING)) {
      await this.writerTurn(text, signal);
      return;
    }
    // The GitHub panel's pull-request writer: the same, for a branch's changes.
    if (text.startsWith(PR_WRITER_OPENING)) {
      await this.prWriterTurn(text, signal);
      return;
    }
    if (text.startsWith(READ_SYSTEM) || text.startsWith(PROGRESS_SYSTEM)) {
      await this.cardReaderTurn(text, signal);
      return;
    }
    try {
      if (/\baskexpiry\b/i.test(text)) {
        // A routine approval whose timeout already passed: the sweep must deny it
        // fail-closed ("denied: no answer in N min") instead of dropping it silently.
        const approved = await this.askExpires(signal);
        if (!approved) {
          this.emit({ type: "notice", level: "warning", text: "Fake tool denied" });
          await this.reply(`Denied: ${text}`, signal);
          return;
        }
      } else if (/\basktimeout\b/i.test(text)) {
        const approved = await this.askTimeout(signal);
        if (!approved) {
          this.emit({ type: "notice", level: "warning", text: "Fake tool timed out" });
          await this.reply(`Denied: ${text}`, signal);
          return;
        }
      } else if (/\bask\b/i.test(text)) {
        // "ask twice" raises two requests at once (stacked approvals).
        const asks = /\btwice\b/i.test(text) ? [this.ask(signal, "bash"), this.ask(signal, "read")] : [this.ask(signal)];
        const approved = (await Promise.all(asks)).every(Boolean);
        if (!approved) {
          this.emit({ type: "notice", level: "warning", text: "Fake tool denied" });
          await this.reply(`Denied: ${text}`, signal);
          return;
        }
      }
      if (/\bsudo\b/i.test(text)) {
        // Hermes's one-string prompt: a masked answer, sent once and not recorded.
        const value = await this.secret(signal, "Sudo password", "The fake agent wants to run:\n\nsudo du -xh --max-depth=1 /");
        await this.reply(value ? "Password accepted" : "Password skipped", signal);
        return;
      }
      if (/\bwait\b/i.test(text)) {
        // A provider wait, as Hermes reports one: the harness's own status line, then cleared.
        this.emit({ type: "extension_status", key: "fake:status", text: "Provider temporarily unavailable — retrying in 2s (cycle 1/5)" });
        if (signal.aborted) throw new Aborted();
        // A stop ends the wait at once, as a real harness's retry timer does: a plain sleep held every close of a
        // chat whose prompt merely contained the word (a handoff's briefing does) for the full second and a half.
        await new Promise<void>((resolve) => {
          const timer = setTimeout(done, /\bwait long\b/i.test(text) ? 6000 : 1500);
          function done() {
            clearTimeout(timer);
            signal.removeEventListener("abort", done);
            resolve();
          }
          signal.addEventListener("abort", done, { once: true });
        });
        if (signal.aborted) throw new Aborted();
        this.emit({ type: "extension_status", key: "fake:status", text: null });
      }
      if (/\blongcode\b/i.test(text)) {
        const source = Array.from({ length: 72 }, (_, i) => `const fact${String(i + 1).padStart(2, "0")} = ${i + 1};`).join("\n");
        await this.say(`Here is a complete implementation, not a truncated fixture.\n\n\`\`\`ts\n${source}\n\`\`\`\n\n**Conclusion:** all seventy-two code lines remain available for copying.\n\n${Array.from({ length: 34 }, (_, i) => `Explanation ${i + 1}: this paragraph is deliberately long enough to need a reader-directed fold.`).join("\n\n")}`, signal);
        return;
      }
      if (/\bbloat\b/i.test(text)) for (let i = 0; i < 70; i++) this.session.messages.push({ role: "custom", content: "filler" });
      if (/\bquiz\b/i.test(text)) {
        const chose = await this.question(signal, /\bdescribed\b/i.test(text));
        await this.reply(`Chose: ${chose}`, signal);
        return;
      }
      if (/\bformquestion\b/i.test(text)) {
        const data = await this.formQuestion(signal);
        await this.reply(`Submitted: ${JSON.stringify(data)}`, signal);
        return;
      }
      if (/\brecall\b/i.test(text)) {
        // A memory extension's recall, as pi-book injects it (a displayed custom message).
        const recall = extensionMessage("book-recall", "<memory>\nYour memory book: notes about the user.\n- prefers tabs over spaces\n</memory>");
        if (recall) this.emit({ type: "notice", level: "info", ...recall });
      }
      if (/\btool\b|\bbig\b|\bask\b/i.test(text)) await this.tool(/\bbig\b/i.test(text) ? "big" : "read", signal);
      if (/\bedit\b/i.test(text)) await this.tool("edit", signal);
      // The delegated child's guard scenario: an out-of-scope write the task's scope refuses,
      // before the run goes on. A capable harness denies it before the tool runs.
      if (/\bunsafe\b/i.test(text)) await this.tool("unsafe", signal);
      if (/\bdesktop\b/i.test(text)) await this.tool("desktop", signal);
      if (/\bskillcall\b/i.test(text)) await this.call({ name: "skill", args: { name: "dsh-doc" }, output: '<skill_content name="dsh-doc">\nInstructions\n</skill_content>' }, signal);
      if (/\bshowcase\b/i.test(text)) for (const call of this.showcase()) await this.call(call, signal);
      if (/\bsubagents\b/i.test(text)) await this.subagents(signal, /\blong\b/i.test(text) ? 48 : 12);
      if (/\bevalagents\b/i.test(text)) await this.evalAgents(signal);
      if (/\binterleaved\b/i.test(text)) {
        // A reply to the user, then a command, then the answer: the reply is not process text.
        await this.reply("this is reply block 1", signal);
        await this.call({ name: "bash", args: { command: "sleep 1" }, output: "" }, signal);
      }
      if (/\balignexamples\b/i.test(text)) {
        // The dense command/thought mix the row's shared icon and disclosure grammar must survive.
        // It follows ordinary tool events; no caller can introduce arbitrary HTML or fake a style result.
        await this.call({ name: "bash", args: { command: "hyprctl layers -j | python3 -c 'import json,sys; print(json.load(sys.stdin)[\"layers\"])'", timeout: 2200 }, output: "Error: Command exited with code 1", isError: true, details: { exit: 1 } }, signal);
        await this.think("The top-level layer object may not be arrays, so inspect its keys before unpacking.", signal);
        await this.call({ name: "bash", args: { command: "hyprctl layers 2>&1 | head -40", timeout: 2500 }, output: "background\nbottom\noverlay" }, signal);
        await this.call({ name: "bash", args: { command: "hyprctl monitors -j | jq '.[] | {name, width, height, x, y, scale, reserved}'", timeout: 2500 }, output: '[{"name":"eDP-1","width":1920}]' }, signal);
        await this.think("One monitor, not per-output workspaces. I need to create windows on both outputs **explicitly**.", signal);
        await this.call({ name: "bash", args: { command: "p=/nix/store/awui-neo-sdl3-1.2.4-i8cp0kvx0cygkdzn7hyjyyk5g1jawhwm-b387106e0f4ca991ffd4/src/core/linux/SDL_evdev.c; cmp -s \"$p\" /tmp/xdg-shell-kbdl/SDL_evdev.c >/dev/null && echo IDENTICAL || echo DIFFER", timeout: 1500 }, output: "DIFFER" }, signal);
        await this.think("The Tern copy has my extra patches. Reconcile SDL2 with the existing T2 fork before writing the launcher/desktop entry.", signal);
        await this.call({ name: "bash", args: { command: "hyprctl clients -w", timeout: 1500 }, output: "Window started\nMapStarted" }, signal);
        return;
      }
      if (/\bwidethought\b/i.test(text)) {
        // A call, then a step that only thinks, shaped like narration (it still folds as a Thought), then another call.
        await this.call({ name: "bash", args: { command: "ls -l /sys/class/sound/card0" }, output: "card0 -> ../../devices/usb5/5-1.1/5-1.1:1.1/sound/card0" }, signal);
        await this.think(WIDE_THOUGHT, signal);
        await this.call({ name: "bash", args: { command: "udevadm info /sys/class/sound/card0" }, output: "E: ID_MODEL=ACCENTUM_Plus" }, signal);
      }
      if (/\blabeledthought\b/i.test(text)) {
        // A call, thinking with a labelled fence and an unlabeled one, another call: the labelled block keeps its
        // slim header and names its language, and the unlabeled one has no header band at all.
        await this.call({ name: "bash", args: { command: "ls -l /sys/class/sound/card0" }, output: "card0 -> ../../devices/usb5/5-1.1/5-1.1:1.1/sound/card0" }, signal);
        await this.think(FENCED_THOUGHT, signal);
        await this.call({ name: "bash", args: { command: "udevadm info /sys/class/sound/card0" }, output: "E: ID_MODEL=ACCENTUM_Plus" }, signal);
      }
      if (/\bcodethought\b/i.test(text)) {
        // A thought whose first line has inline code: the folded preview draws the same chips the opened body does,
        // so the line expanding into the paragraph does not change its look on the way.
        await this.call({ name: "bash", args: { command: "grep -c '= {' flake.nix" }, output: "26" }, signal);
        await this.think("`nixpkgs-master.url = ...` is a one-liner — my grep for `= {` missed it. So total = 26 + 1 = 27.\n\nLet me verify with a count.", signal);
        await this.call({ name: "bash", args: { command: "nix eval .#inputs --apply builtins.length" }, output: "27" }, signal);
      }
      if (/\bevalcells\b/i.test(text)) await this.evalCells(signal);
      if (/\bscript-one\b/i.test(text)) await this.codemodeScript(signal, {
        source: "const hit = await tools.bash({ command: \"grep -o 'Ran a script' src/shared/tool-row.ts\" });\nreturn hit;",
        inner: [{ name: "bash", args: { command: "grep -o 'Ran a script' src/shared/tool-row.ts" }, status: "ok", durationMs: 38, text: "Ran a script" }],
        output: "Script completed\nWall time 0.1 seconds\nOutput:\nRan a script",
      });
      if (/\bscript-cmds\b/i.test(text)) await this.codemodeScript(signal, {
        source: "const cmds = [\n  \"grep -n scriptSummary src/shared/tool-row.ts\",\n  \"cat src/shared/tool-row.ts\",\n];\nfor (const c of cmds) await tools.bash({ command: c });",
        inner: [
          { name: "bash", args: { command: "grep -n scriptSummary src/shared/tool-row.ts" }, status: "ok", durationMs: 22, text: "99:export function scriptSummary" },
          { name: "bash", args: { command: "cat src/shared/tool-row.ts" }, status: "ok", durationMs: 14, text: "// A tool call worded as a sentence" },
        ],
        output: "Script completed\nWall time 0.2 seconds\nOutput:\ndone",
      });
      if (/\bscript-run\b/i.test(text)) {
        await this.codemodeScript(signal, {
          source: "await tools.bash({ command: \"cat README.md\" });\nawait tools.bash({ command: \"grep -n TODO src\" });",
          inner: [
            { name: "bash", args: { command: "cat README.md" }, status: "ok", durationMs: 12, text: "# awui" },
            { name: "bash", args: { command: "grep -n TODO src" }, status: "cancelled", durationMs: 800, text: "" },
          ],
          hang: true,
        });
        return;
      }

      if (/\bscript-stack\b/i.test(text)) await this.codemodeScript(signal, {
        source: "const hit = await tools.grep({ pattern: \"ToolIcon\", path: \"src/web\" });\nconst file = await tools.read({ path: \"src/web/tool-kinds.ts\" });\nawait tools.edit({ path: \"src/web/tool-kinds.ts\", oldText: \"a\", newText: \"b\" });\nawait tools.bash({ command: \"npm run typecheck\" });\nreturn hit;",
        inner: [
          { name: "grep", args: { pattern: "ToolIcon", path: "src/web" }, status: "ok", durationMs: 34, text: "src/web/tool-kinds.ts:1" },
          { name: "read", args: { path: "src/web/tool-kinds.ts" }, status: "ok", durationMs: 12, text: "export function toolKinds() {}" },
          { name: "edit", args: { path: "src/web/tool-kinds.ts", oldText: "a", newText: "b" }, status: "ok", durationMs: 8, text: "ok" },
          { name: "bash", args: { command: "npm run typecheck" }, status: "ok", durationMs: 4200, text: "ok" },
        ],
        output: "Script completed\nWall time 4.3 seconds\nOutput:\nok",
      });
      if (/\bcodemode\b/i.test(text)) await this.codemode(signal);
      if (/\bslowthought\b/i.test(text)) {
        // A thought read out slowly, then a command: the row is open while it streams and folds once the call starts.
        // A bold word in it: the summary line previews the words, so the markers must not reach it (app.spec).
        await this.think("Looking for the card's **model**, then its driver, before running the command.", signal, 8);
        await this.call({ name: "bash", args: { command: "npm run check" }, output: "ok" }, signal);
      }
      if (/\btailthought\b/i.test(text)) {
        // A call, then a thought as the run's last word: the card's tail is a collapsed thought row, so
        // the "no gutter under a collapsed last row" rule has to reach a thought, not only a tool row.
        await this.call({ name: "bash", args: { command: "git push" }, output: "To github.com:drishal/awui\n   a1b2c3..d4e5f6  test -> test" }, signal);
        await this.think("Pushed successfully. Summarize briefly.", signal);
        // The thought folds as the run moves on: hold the run here, so a test has the user's state —
        // a live card whose tail is a collapsed thought — long enough to look at it.
        await this.pause(signal, 100);
      }
      if (/\bworkreply\b/i.test(text)) {
        // Work, a reply to the user, then work again: the stretch above the reply folds away as the reply lands.
        // Two calls a side, so each stretch is a card with a header (one call is a row of its own), and the
        // second side's command prints a line at a time, so a test can look while the run goes.
        await this.call({ name: "bash", args: { command: "npm run build" }, output: "built" }, signal);
        await this.call({ name: "read", args: { path: "dist/index.js" }, output: "// built" }, signal);
        await this.reply("The build is fine; now the tests.", signal);
        const lines = Array.from({ length: 6 }, (_, i) => ` \u2713 tests/unit/case-${i + 1}.test.ts`);
        await this.call(
          { name: "bash", args: { command: "npm test" }, output: lines.join("\n"), updates: lines.map((_, i) => lines.slice(0, i + 1).join("\n")) },
          signal,
        );
        await this.call({ name: "read", args: { path: "test-results/last.txt" }, output: "all good" }, signal);
      }
      if (/\bmoaref\b/i.test(text)) {
        // A MoA turn's reference advice: each is a notice whose detail is Markdown, with the fan-out on the status line.
        this.emit({ type: "extension_status", key: "fake:status", text: "MoA · 1/2 references done" });
        this.emit({ type: "notice", level: "info", title: "MoA · opencode-go:glm-5.3-flash (1/2)", text: "MoA reference advice from opencode-go:glm-5.3-flash", detail: "## Advice one\n\nUse `cache` for repeats.", detailFormat: "markdown" });
        this.emit({ type: "notice", level: "info", title: "MoA · opencode-go:deepseek-v4.1-flash (2/2)", text: "MoA reference advice from opencode-go:deepseek-v4.1-flash", detail: "- fast\n- cheap", detailFormat: "markdown" });
        this.emit({ type: "extension_status", key: "fake:status", text: null });
      }
      if (/\bjobend\b/i.test(text)) {
        await this.call({ name: "bash", args: { command: "sleep 40; tail build.log" }, output: "one\ntwo" }, signal);
        this.emit({ type: "notice", level: "info", title: "Background task", text: 'Background command "Nix build of 30 chained test steps" completed (exit code 0)', ambient: false });
        await this.call({ name: "bash", args: { command: "grep -n error build.log" }, output: "none" }, signal);
        this.emit({ type: "notice", level: "info", title: "Background task", text: 'Background command "Lint" failed with exit code 2', ambient: false });
        this.emit({ type: "notice", level: "warning", text: "Retrying the API call (attempt 1/3)", ambient: false });
        await this.call({ name: "read", args: { path: "build.log" }, output: "ok" }, signal);
      }
      if (/\bnoticefold\b/i.test(text)) {
        // Work, a reply, an extension's notice (pi's kendex event), then a second reply: the
        // notice's stretch holds no tool, so it draws inline — not a fold card with an empty header.
        await this.call({ name: "bash", args: { command: "sleep 1" }, output: "" }, signal);
        await this.reply("First reply, then the notice.", signal);
        this.emit({ type: "notice", level: "info", title: "Kendex background tasks:event", text: "Background task bg-1 finished.", detail: "Background task bg-1 finished.\nCommand: npm run e2e" });
        await this.reply("Second reply, after the notice.", signal);
      }
      if (/\bafterreply\b/i.test(text)) {
        // The answer, then a tool call after it: that work keeps its place below the reply.
        await this.reply("The answer comes first.\n\nThen the agent keeps working.", signal);
        await this.call({ name: "bash", args: { command: "npm run lint" }, output: "clean" }, signal);
        return;
      }
      if (/\bmidcompact\b/i.test(text)) {
        // A harness that compacts the context inside a run (pi does, when the window fills) and goes on with it.
        this.emit({ type: "compacting", active: true });
        await this.pause(signal, 60);
        this.emit({ type: "compacting", active: false });
        this.emit({ type: "notice", level: "info", text: "Compacted conversation automatically" });
        // Reopened, the session holds the summary and the rest of this run: calls whose prompt is gone.
        this.session.earlier = [...(this.session.earlier ?? []), ...this.session.messages];
        this.session.messages = [{ role: "compactionSummary", summary: "fake", tokensBefore: 0 }];
        await this.pause(signal, 60);
      }
      if (/\bunfinished\b/i.test(text)) {
        // A call whose result never comes, as a cancelled question leaves it: the run settles with it open.
        this.emit({ type: "tool_start", toolCallId: "unfinished-1", name: "ask_user", args: { questions: [{ id: "q1", prompt: "Tea?" }] } });
        await this.pause(signal);
        this.emit({ type: "settled" });
        return;
      }
      if (/\bhalfdone\b/i.test(text)) {
        const toolCallId = randomUUID();
        this.emit({ type: "tool_start", toolCallId, name: "bash", args: { command: "npm run build" } });
        this.emit({ type: "tool_update", toolCallId, output: "compiling 1/3\ncompiling 2/3" });
        await new Promise<void>((resolve) => signal.addEventListener("abort", () => resolve(), { once: true }));
        return;
      }
      if (/\bstopstuck\b/i.test(text)) {
        // A stop the harness takes without ever saying the run is over, with a question open (pi did this once).
        this.emit({ type: "tool_start", toolCallId: "stuck-1", name: "ask_user", args: { questions: [{ id: "q1", prompt: "Coffee?" }] } });
        await new Promise<void>((resolve) => {
          this.unstick = resolve;
        });
        return;
      }
      if (/\bticking\b/i.test(text)) {
        // A test run printing a line a file, as a long command does while you watch it.
        const lines = Array.from({ length: 6 }, (_, i) => ` ✓ tests/unit/step-${i + 1}.test.ts`);
        const updates = lines.map((_, i) => lines.slice(0, i + 1).join("\n"));
        await this.call({ name: "bash", args: { command: "npm test" }, output: `${updates[updates.length - 1]}\n\n Tests  6 passed (6)`, updates }, signal);
      }
      if (/\btoolchain\b/i.test(text)) {
        // Three calls followed by a pause, not a thought, so the card's last direct child stays a tool row.
        await this.call({ name: "web_fetch", args: { url: "https://example.com/docs" }, output: "Documentation" }, signal);
        await this.call({ name: "grep", args: { pattern: "toolStyle", path: "src/web" }, output: "src/web/styles/tool-card.css" }, signal);
        await this.call({ name: "read", args: { path: "src/web/styles/tool-card.css" }, output: "Cards finish on their rows." }, signal);
        await this.pause(signal, 100);
      }
      if (/\bmanycalls\b/i.test(text)) {
        for (let n = 1; n <= 12; n++) await this.call({ name: "read", args: { path: `src/part-${n}.ts` }, output: `// part ${n}` }, signal);
      }
      if (/\bfacts\b/i.test(text)) {
        // An adapter that states a result's facts, beside a `details` blob that disagrees with them:
        // the fold reads the facts, and the blob only for what they do not cover.
        await this.call(
          {
            name: "edit",
            args: { path: "src/app.ts", old_string: "one", new_string: "two" },
            output: "Edited src/app.ts (+1 -1)",
            details: { changes: [{ path: "src/other.ts", kind: { type: "update" }, diff: "@@ -1 +1 @@\n-from details\n+the other file" }] },
            facts: { diff: { lines: [{ kind: "del", text: "from details", line: 1 }, { kind: "add", text: "from facts", line: 1 }], added: 1, removed: 1 } },
          },
          signal,
        );
        await this.call({ name: "shell", args: { command: "npm test" }, output: "boom", details: { exit: 0 }, facts: { exitCode: 2 }, toolKind: "command" }, signal);
      }
      if (/\bimagecall\b/i.test(text)) {
        // A read of a picture: Pi's read answers with a text line and an image block.
        await this.call(
          {
            name: "read",
            args: { path: "docs/screenshots/usage.png" },
            output: "Read image file [image/png]",
            images: [{ mimeType: "image/png", data: FAKE_PICTURE }],
          },
          signal,
        );
      }
      if (/\bjoboverflow\b/i.test(text)) {
        const job = {
          jobId: LONG_JOB_ID, type: "bash", status: "running", label: `npm test ${LONG_JOB_ID}`, intent: `Extreme job metadata ${LONG_JOB_ID}`,
          widget: {
            title: "Extreme job metadata", stage: LONG_JOB_ID,
            headline: { text: "100000000000000000000", label: "milliseconds elapsed in a deliberately long measurement" },
            blocks: [
              { kind: "stat", items: [{ label: "passed and checked checks", text: "100000000000", tone: "success" }, { label: "failed tasks waiting on approval", text: "100000000000", tone: "error" }] },
              { kind: "spark", label: "many per microsecond measured during this deliberately long test", values: [2, 5, 9, 12], last: "100000000000000000000" },
              { kind: "text", text: LONG_JOB_ID },
            ],
          },
        };
        await this.call(
          { name: "wait", args: { i: job.intent }, output: "Still running", details: { op: "wait", jobs: [job] } },
          signal,
        );
      }
      if (/\bbgjob\b/i.test(text)) {
        // omp: a backgrounded bash starts the job, a wait streams its widget, and an async-result says how it ended.
        const command = "npm run test:e2e:fast";
        await this.call(
          {
            name: "bash",
            args: { command, i: "Running the e2e suite" },
            output: "Backgrounded as job bg_1; its output is injected into the conversation as a follow-up the moment it finishes.",
            details: { async: { state: "running", jobId: "bg_1", type: "bash" }, timeoutSeconds: 600 },
          },
          signal,
        );
        const widget = (passed: number, failed: number, done: boolean) => ({
          title: "e2e fast · 12 tests",
          stage: done ? `${passed} passed, ${failed} failed` : `[chromium] › tests/e2e/tabs.spec.ts:${passed * 10}:1 › case ${passed + failed + 1}`,
          headline: { text: String(passed), label: "passed" },
          blocks: [
            { kind: "meter", label: "tests done", value: (passed + failed) / 12, text: `${passed + failed}/12`, tone: failed > 0 ? "warning" : "success" },
            { kind: "stat", items: [{ label: "passed", text: String(passed), tone: "success" }, { label: "failed", text: String(failed), tone: failed > 0 ? "error" : "muted" }] },
            { kind: "grid", label: "tests", items: Array.from({ length: passed + failed }, (_, i) => ({ label: String(i + 1), text: i === 2 && failed > 0 ? "✘" : "✓", tone: i === 2 && failed > 0 ? "error" : "success" })) },
          ],
        });
        const job = (passed: number, failed: number, done: boolean) => ({ id: "bg_1", type: "bash", status: done ? "completed" : "running", label: command, intent: "Running the e2e suite", widget: widget(passed, failed, done) });
        const steps: Array<[number, number]> = [
          [1, 0],
          [2, 0],
          [3, 1],
          [6, 1],
          [9, 1],
        ];
        await this.call(
          {
            name: "wait",
            args: { i: "Waiting for the suite" },
            output: "Job bg_1 completed",
            updates: steps.map(([p, f]) => `waiting on 1 job (${p + f}/12)`),
            updateDetails: steps.map(([p, f]) => ({ op: "wait", jobs: [job(p, f, false)] })),
            details: { op: "wait", jobs: [{ ...job(11, 1, true), durationMs: 4200 }] },
          },
          signal,
        );
        const report = { jobs: [{ jobId: "bg_1", type: "bash", status: "completed", label: command, durationMs: 4200 }] };
        this.record({ role: "custom", customType: "async-result", display: false, content: "<system-notice>\nBackground job bg_1 has completed.\n11 passed, 1 failed\n</system-notice>", details: report });
        this.emit({ type: "job_reports", jobs: jobReports("async-result", "11 passed, 1 failed", report) });
      }
      if (/\borphantask\b/i.test(text)) {
        // omp's delegated task spawned and never heard of again (the run settled with it open,
        // as the EsetResearch transcript reads): still "running" at settle, so the UI folds it.
        await this.call(
          {
            name: "task",
            args: { context: "Research the thing", i: "Researching" },
            output: "Spawned agent `EsetResearch` (job `EsetResearch`).",
            details: { async: { state: "running", jobId: "EsetResearch", type: "task" } },
          },
          signal,
        );
        // No wait, no async-result: the run just ends.
      }
      if (/\borphanshell\b/i.test(text)) {
        // A backgrounded shell whose async-result never arrived (the server went away before it fired):
        // the run settles with a `running` shell job on the file, which resume must reconcile.
        await this.call(
          {
            name: "bash",
            args: { command: "sleep 30", i: "Sleeping" },
            output: "Backgrounded as job bg_1",
            details: { async: { state: "running", jobId: "bg_1", type: "bash" } },
          },
          signal,
        );
      }
      if (/\be2eprogress\b/i.test(text)) {
        // Playwright's line reporter: the total up front, then [n/N] as each test starts, a failure numbered as it lands.
        const lines = ["Running 8 tests using 1 worker", ""];
        const updates: string[] = [];
        for (let n = 1; n <= 8; n++) {
          lines.push(`[${n}/8] [chromium] › tests/e2e/tabs.spec.ts:${n * 10}:1 › case ${n}`);
          if (n === 4) lines.push("  1) [chromium] › tests/e2e/tabs.spec.ts:30:1 › case 3 ─────");
          updates.push(lines.join("\n"));
        }
        await this.call({ name: "bash", args: { command: "npx playwright test tests/e2e/tabs.spec.ts" }, output: `${lines.join("\n")}\n\n  1 failed\n  7 passed (12.0s)`, updates }, signal);
      }
      if (/\bbuildprogress\b/i.test(text)) {
        const crates = ["libc", "regex", "serde", "tokio", "awui-view", "awui-serve"];
        const bars = crates.map((crate, i) => `   Compiling ${crate} v1.0.0\n    Building [${"=".repeat(i * 4)}>${" ".repeat(24 - i * 4)}] ${i + 1}/7: ${crate}`);
        const updates = bars.map((_, i) => bars.slice(0, i + 1).join("\r"));
        await this.call({ name: "bash", args: { command: "cargo build" }, output: `${bars.join("\r")}\r    Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 4.20s`, updates }, signal);
        const lines = Array.from({ length: 7 }, (_, i) => `(${i === 3 ? "fail" : "pass"}) case ${i + 1} [1.20ms]`);
        await this.call({ name: "bash", args: { command: "bun test" }, output: `${lines.join("\n")}\n\n 6 pass\n 1 fail`, updates: lines.map((_, i) => lines.slice(0, i + 1).join("\n")) }, signal);
      }
      if (/\btestrun\b/i.test(text)) {
        // A test run that ends with one failure, as Vitest prints it.
        const output = " RUN  v5.0.3 /work\n\n \u276f tests/unit/sum.test.ts (2 tests | 1 failed) 10ms\n   \u00d7 keeps the order of two lists 7ms\n\n FAIL  tests/unit/sum.test.ts > keeps the order of two lists\nAssertionError: expected [ 1, 2 ] to deeply equal [ 2, 1 ]\n\n Test Files  1 failed (1)\n      Tests  1 failed | 1 passed (2)\n   Duration  220ms";
        await this.call({ name: "bash", args: { command: "npm test" }, output }, signal);
      }
      if (/\blonglog\b/i.test(text)) {
        await this.call({ name: "bash", args: { command: "npm run build" }, output: Array.from({ length: 40 }, (_, n) => `build step ${n + 1} done`).join("\n"), details: { exit: 0 } }, signal);
      }
      if (/\boddresult\b/i.test(text)) {
        await this.call({ name: "bash", args: { command: "./verify.sh" }, output: "suite smoke\n3 scenarios ok, 1 broken\nbroken: checkout pays with a card", isError: true, details: { exit: 1 } }, signal);
      }
      if (/\btoolfail\b/i.test(text)) {
        await this.call({ name: "bash", args: { command: "npm run e2e" }, output: "Error: port 4791 is already in use\n    at Server.setupListenHandle", isError: true, details: { exit: 1 } }, signal);
      }
      if (/\btodoflip\b/i.test(text)) {
        // A running conversation reports the same todo going from active to completed.
        const completed = /\bfinish\b/i.test(text);
        this.emit({ type: "todos", todos: [{ text: "Complete the live task", status: completed ? "completed" : "in_progress" }] });
      }
      if (/\btodoevolving\b/i.test(text)) {
        // A todo call's body and the dock's row use one action on the same task.
        await this.call({ name: "todo", args: { action: "update", id: 1, status: "completed" }, output: "Updated #1", details: { tasks: [{ id: 1, subject: "Complete the live task", status: "completed" }] } }, signal);
      }
      if (/\btodolist\b/i.test(text)) {
        // rpiv-todo (`todo`): one action on a numbered list, whose result carries the whole list again.
        // "todolist tail" ends the list on the row in progress (a spinner while the run goes, a still clock
        // after) and "todolist finished" on a done one, so the dock card's last row can be measured in each.
        const last = /\bfinished\b/i.test(text) ? "completed" : /\btail\b/i.test(text) ? "in_progress" : "pending";
        const tasks = [
          { id: 1, subject: "Read the tool card", status: "completed" },
          { id: 2, subject: "Draw the reason inline", status: last === "pending" ? "in_progress" : "completed" },
          { id: 3, subject: "Run the suite", status: last },
        ];
        const movedId = last === "pending" ? 2 : 3;
        const movedStatus = last === "pending" ? "in_progress" : last;
        await this.call(
          {
            name: "todo",
            args: { action: "update", id: movedId, status: movedStatus },
            output: `Updated #${movedId} (pending → ${movedStatus})`,
            details: { action: "update", params: { action: "update", id: movedId, status: movedStatus }, tasks, nextId: 4 },
          },
          signal,
        );
      }
      if (/\bplanned\b/i.test(text)) {
        // A plan handed over for review, as Claude Code's ExitPlanMode does it.
        const plan = "## Plan\n\n1. Read `src/app.ts`\n2. Split the handler\n3. Add a test\n4. Run the suite\n5. Update the README\n6. Check the build\n7. Tidy the imports\n8. Write the commit\n9. Push it\n10. Tell the user";
        await this.call({ name: "ExitPlanMode", args: { plan }, output: "User has approved your plan." }, signal);
      }
      if (/\brender\b|\bhtmlrender\b/i.test(text)) await this.render(signal, { second: /\bsecondreport\b/i.test(text), title: "Second report" });
      // The same page through omp's `write xd://render_html` device, whose result keeps
      // the tool's text only: the reference rides that text's last line instead of details.
      if (/\bxdrender\b/i.test(text)) await this.render(signal, { device: true });
      if (/\bdelegate\b/i.test(text)) await this.delegate(signal, text);
      if (/\bratelimit\b/i.test(text)) {
        // A stop on a usage limit, worded as Claude Code words it (the reset as an epoch after "|").
        const error = `Claude AI usage limit reached|${Math.floor(Date.now() / 1000) + 3600}`;
        this.emit({ type: "assistant_start", model: this.model });
        await this.pause(signal);
        this.record({ role: "assistant", content: [], stopReason: "error", errorMessage: error });
        this.emit({ type: "assistant_end", text: "", thinking: "", error });
        return;
      }
      if (/\bsilent\b/i.test(text)) {
        // A run that ends with no answer at all: what a quiet routine's chat settles with.
        this.emit({ type: "assistant_start", model: this.model });
        await this.pause(signal);
        this.record({ role: "assistant", content: [] });
        this.emit({ type: "assistant_end", text: "", thinking: "" });
        return;
      }
      if (/\bmermaidedit\b/i.test(text)) {
        // Match node ids across two complete layouts so the SVG can follow its own map.
        await this.say(text.includes("TB") ? "```mermaid\nflowchart TB\nA[Start] --> B[Render]\nB --> C[SVG]\n  A --> D[Extra]\n```" : "```mermaid\nflowchart LR\nA[Start] --> B[Render]\nB --> C[SVG]\n  A --> D[Extra]\n```", signal, true);
        return;
      }
      if (/\bquietrun\b/i.test(text)) {
        await this.reply("QUIET: nothing needed today.", signal);
        return;
      }
      if (/\bmermaidflow\b/i.test(text)) {
        // One complete mermaid fence, in small chunks: a test watches the diagram appear as the answer grows.
        await this.say("Here is the flow:\n\n```mermaid\nflowchart LR\n  A[Start] --> B[Render]\n  B --> C[SVG]\n```\n", signal, true);
        return;
      }
      if (/\bmermaidwide\b/i.test(text)) {
        // Natural width beyond the transcript: Pele's controls should let the reader zoom and pan. Streamed at
        // the normal pace: nothing here watches the diagram grow, and eight characters a chunk took 11 s.
        await this.say("A wide flow:\n\n```mermaid\nflowchart LR\n  A[One] --> B[Two] --> C[Three] --> D[Four]\n  D --> E[Five] --> F[Six] --> G[Seven] --> H[Eight]\n  H --> I[Nine] --> J[Ten] --> K[Eleven] --> L[Twelve]\n```\n", signal);
        return;
      }
      if (/\bmermaidtypes\b/i.test(text)) {
        // Four lazy-loaded families in one answer: the loader and CSP path must work beyond flowcharts. The normal
        // pace, too: the slow one spent 16 s streaming four small fences.
        await this.say("Four diagram kinds:\n\n```mermaid\nsequenceDiagram\n  Alice->>Bob: Hello\n  Bob-->>Alice: Reply\n```\n\n```mermaid\nstateDiagram-v2\n  [*] --> Idle\n  Idle --> Done\n```\n\n```mermaid\nclassDiagram\n  class Agent\n  Agent : +run()\n```\n\n```mermaid\npie title Jobs\n  \"Done\": 8\n  \"Open\": 2\n```\n", signal);
        return;
      }
      if (/\bmermaidbad\b/i.test(text)) {
        // A fence Pele cannot draw once the answer settles: the source and a quiet note, never a banner.
        await this.say("A diagram that will not draw:\n\n```mermaid\nflowchart LR\n  A]broken[ --> B[Render]\n```\n", signal, true);
        return;
      }
      if (/\bfail\b/i.test(text)) {
        this.emit({ type: "assistant_start", model: this.model });
        await this.pause(signal);
        this.record({ role: "assistant", content: [], stopReason: "error", errorMessage: "Fake failure" });
        this.emit({ type: "assistant_end", text: "", thinking: "", error: "Fake failure" });
        return;
      }
      // The answer is about the user's words: a prompt may carry a hidden contract (envelope.ts),
      // and a fixture that repeated it would put it in the transcript the app promises to keep clean.
      await this.reply(`Echo: ${visibleOfEnvelope(text)}`, signal, /\bslow and long\b/i.test(text) ? 120 : /\bslow\b/i.test(text) ? 60 : 1);
      while (this.steering.length > 0) {
        const steer = this.steering.shift() as string;
        this.emitQueue();
        this.record({ role: "user", content: steer });
        this.emit({ type: "user_message", text: steer });
        await this.reply(`Steered: ${steer}`, signal);
      }
    } catch (error) {
      if (!(error instanceof Aborted)) throw error;
      this.record({ role: "assistant", content: [], stopReason: "aborted" });
      this.emit({ type: "assistant_end", text: this.partial, thinking: "", error: "Stopped" });
    }
  }

  /** Board scenarios: the words live in the envelope's current-request section, never in the charter. */
  private async boardTurn(task: string, envelope: string, signal: AbortSignal): Promise<void> {
    const { name, handle, permitted } = boardIdentity(envelope);
    if (/\broomwork\b/i.test(task)) {
      // A run with work before its reply, so a room shows the chat's fold over the answer.
      await this.think(`Looking at what ${name} was asked before answering.`, signal);
      await this.render(signal);
      await this.call({ name: "read", args: { path: "README.md" }, output: "# Fake README\nhello" }, signal);
      await this.call({ name: "bash", args: { command: "git log --oneline -3" }, output: "a1b2c3d first\nd4e5f6a second\n0a1b2c3 third" }, signal);
      await this.reply(`${name} (@${handle}) read the README and the last three commits; nothing blocks the plan.`, signal);
      return;
    }
    if (/\broomtwice\b/i.test(task)) {
      await this.say(`Answer from ${name} (@${handle}) about: ${task.slice(0, 80)}`, signal);
      return;
    }
    if (/\bslow\b/i.test(task)) {
      // A long, slowly streamed answer, so tests can act while the run is live.
      await this.say(`Echo from ${name}: ${task}\n${"x".repeat(400)}`, signal, true);
      return;
    }
    if (task === "ask" || /^ask\b/i.test(task)) {
      // The ordinary approval scenario, inside a room: only the user can answer it.
      const approved = await this.ask(signal);
      await this.say(approved ? "Approved path." : "Denied path.", signal);
      return;
    }
    if (/\bformquestion\b/i.test(task)) {
      // omp 19.1's whole-form ask, raised by a bot: only the user fills it in.
      const data = await this.formQuestion(signal);
      await this.say(`Submitted: ${JSON.stringify(data)}`, signal);
      return;
    }
    if (!/\bconsult/.test(task)) {
      // usagevary and every plain Board request: a short, distinguishable answer.
      await this.say(`Echo from ${name}: ${task.slice(0, 200)}`, signal);
      return;
    }
    const consultant = envelope.includes("## Consultations") && !envelope.includes(CONSULT_RESULTS_MARKER);
    if (consultant) {
      if (/consult-fail/i.test(task)) {
        this.emit({ type: "assistant_start", model: this.model });
        await this.pause(signal);
        this.record({ role: "assistant", content: [], stopReason: "error", errorMessage: "Fake consultant failure" });
        this.emit({ type: "assistant_end", text: "", thinking: "", error: "Fake consultant failure" });
        return;
      }
      if (/consult-ask/i.test(task)) {
        const approved = await this.ask(signal);
        await this.say(`Consultant answer (${approved ? "approved" : "denied"}): ${task.slice(0, 120)}`, signal);
        return;
      }
      await this.say(`Consultant answer from ${name}: ${task.slice(0, 200)}`, signal, /consult-slow/i.test(task));
      return;
    }
    if (envelope.includes(CONSULT_RESULTS_MARKER)) {
      await this.say(`Final answer after consultations: ${task.slice(0, 200)}`, signal);
      return;
    }
    const to = permitted[0] ?? "Scout";
    const question = `Please weigh in on: ${task.slice(0, 300)}`;
    const target = /consult-self/i.test(task) ? handle : /consult-unknown/i.test(task) ? "Outsider" : to;
    const requests = /consult-dup/i.test(task) ? [{ to: target, question }, { to: target, question }] : [{ to: target, question }];
    const document = `${CONSULT_MARKER_BEGIN}\n${JSON.stringify({ version: 1, action: "consult", requests }, null, 2)}\n${CONSULT_MARKER_END}`;
    await this.say(/consult-bad/i.test(task) ? `${document}\n\nHope that helps!` : document, signal);
  }

  /** A reply whose text is exactly what the scenario asked for (no thinking, no bullets). */
  private async say(text: string, signal: AbortSignal, slow = false): Promise<void> {
    this.partial = "";
    this.emit({ type: "assistant_start", model: this.model });
    const size = slow ? 8 : Math.max(4, Math.ceil(text.length / 6));
    for (const chunk of chunks(text, size)) {
      await this.pause(signal, slow ? 15 : 1);
      this.partial += chunk;
      this.emit({ type: "assistant_delta", field: "text", delta: chunk });
    }
    const usage = { input: 1200, output: Math.ceil(text.length / 4), cacheRead: 0, cacheWrite: 0 };
    const cost = { total: (usage.input + usage.output * 5) / 1_000_000 };
    this.record({ role: "assistant", content: [{ type: "text", text }], stopReason: "stop", model: this.model, usage: { ...usage, cost } });
    this.emit({ type: "assistant_end", text, thinking: "", usage });
  }

  private partial = "";

  /** The tool cards' reader (normalizer/reader.ts): the first two counts of the output, its "broken:" line, and one progress template. */
  private async cardReaderTurn(text: string, signal: AbortSignal): Promise<void> {
    if (text.startsWith(PROGRESS_SYSTEM)) return this.say('{"unit":"files","rules":["Linked {done} of {total} files"]}', signal);
    const { output } = JSON.parse(text.slice(READ_SYSTEM.length)) as { output: string };
    const failing = /^broken: (.+)$/m.exec(output)?.[1];
    await this.say(JSON.stringify({ kind: "test", facts: [...output.matchAll(/\d+ [a-z]+(?: ok)?/g)].slice(0, 2).map(([fact]) => fact), ...(failing ? { failing, failed: true } : {}) }), signal);
  }

  /**
   * The GitHub panel's pull-request writer. "prfail" in the chat's prompts makes it error and "prshape" answer without
   * the TITLE/BODY shape; otherwise it writes a draft naming the branch and how many files the stat lists.
   */
  private async prWriterTurn(text: string, signal: AbortSignal): Promise<void> {
    if (/\bprfail\b/i.test(text)) {
      const error = "The fake PR writer failed";
      this.emit({ type: "assistant_start", model: this.model });
      await this.pause(signal);
      this.record({ role: "assistant", content: [], stopReason: "error", errorMessage: error });
      this.emit({ type: "assistant_end", text: "", thinking: "", error });
      return;
    }
    if (/\bprshape\b/i.test(text)) {
      await this.reply("Here is a nice pull request for you.", signal);
      return;
    }
    const branch = /The branch (\S+) in the project/.exec(text)?.[1] ?? "this branch";
    const stat = /Files changed:\n<<<\n([\s\S]*?)\n>>>/.exec(text)?.[1] ?? "";
    const files = stat.split("\n").filter((line) => line.includes("|")).length;
    await this.reply(`TITLE: Describe the work on ${branch}\nBODY:\nFake writer (${this.model}) read ${files} changed file${files === 1 ? "" : "s"}.\n\n## Changes\n\n- What the diff shows.\n\n## Testing\n\n- How it was checked.`, signal);
  }

  /**
   * The writer of a handoff's briefing. Words in the source chat's record choose what it does: "brieffail" errors,
   * "briefslow" never answers (until it is stopped), "brieflong" writes 40 000 characters; otherwise it writes the
   * six headings, saying how much of the record it read.
   */
  private async writerTurn(text: string, signal: AbortSignal): Promise<void> {
    try {
      if (/\bbrieffail\b/i.test(text)) {
        const error = "The fake writer failed";
        this.emit({ type: "assistant_start", model: this.model });
        await this.pause(signal);
        this.record({ role: "assistant", content: [], stopReason: "error", errorMessage: error });
        this.emit({ type: "assistant_end", text: "", thinking: "", error });
        return;
      }
      if (/\bbriefask\b/i.test(text)) {
        // A writer that stops for an approval nobody will see: it must be stopped, not waited for.
        await this.ask(signal);
        await this.reply("Asked and answered.", signal);
        return;
      }
      if (/\bbriefslow\b/i.test(text)) {
        await new Promise<void>((resolve) => signal.addEventListener("abort", () => resolve(), { once: true }));
        throw new Aborted();
      }
      if (/\bbrieflong\b/i.test(text)) {
        let long = "## Goal\n\nA very long briefing.";
        for (let n = 1; long.length < 40_000; n += 1) long += `\n\nParagraph ${n}: ${"w".repeat(80)}`;
        await this.reply(long, signal);
        return;
      }
      const sections = ["Goal", "Done", "Decisions", "Files", "Next steps", "Pitfalls"].map((h) => `## ${h}\n\nFake writer: nothing recorded under ${h.toLowerCase()} beyond the record it was given.`);
      await this.reply(`Fake writer briefing (${this.model}). It read ${text.length} characters of record.\n\n${sections.join("\n\n")}`, signal);
    } catch (error) {
      if (!(error instanceof Aborted)) throw error;
      this.record({ role: "assistant", content: [], stopReason: "aborted" });
      this.emit({ type: "assistant_end", text: this.partial, thinking: "", error: "Stopped" });
    }
  }

  private async reply(text: string, signal: AbortSignal, repeat = 1): Promise<void> {
    this.partial = "";
    this.emit({ type: "assistant_start", model: this.model });
    const thinking = `Considering: ${text.slice(0, 40)}`;
    for (const chunk of chunks(thinking, 3)) {
      await this.pause(signal);
      this.emit({ type: "assistant_delta", field: "thinking", delta: chunk });
    }
    const body = `${text}\n\n${Array.from({ length: repeat }, (_, i) => `- line ${i + 1} with **markdown**`).join("\n")}`;
    // "slow" streams many small chunks so tests can act while the run is live.
    const size = repeat > 1 ? 24 : Math.max(4, Math.ceil(body.length / 8));
    for (const chunk of chunks(body, size)) {
      await this.pause(signal);
      this.partial += chunk;
      this.emit({ type: "assistant_delta", field: "text", delta: chunk });
    }
    const usage = { input: 1200, output: Math.ceil(body.length / 4), cacheRead: 0, cacheWrite: 0 };
    // Priced as pi-ai prices a call, so usage across sessions has a cost to add up.
    const cost = { total: (usage.input * 1 + usage.output * 5) / 1_000_000 };
    this.record({
      role: "assistant",
      content: [
        { type: "thinking", thinking },
        { type: "text", text: body },
      ],
      stopReason: "stop",
      model: this.model,
      usage: { ...usage, cost },
    });
    this.emit({ type: "assistant_end", text: body, thinking, usage });
  }

  /** A step that only thinks: no text and no call, as a model narrates between its calls. */
  private async think(thinking: string, signal: AbortSignal, factor = 1): Promise<void> {
    this.emit({ type: "assistant_start", model: this.model });
    for (const chunk of chunks(thinking, Math.ceil(thinking.length / 6))) {
      await this.pause(signal, factor);
      this.emit({ type: "assistant_delta", field: "thinking", delta: chunk });
    }
    this.record({ role: "assistant", content: [{ type: "thinking", thinking }], stopReason: "stop", model: this.model });
    this.emit({ type: "assistant_end", text: "", thinking });
  }

  /** A true file write kept beside the tool's deterministic diff scenarios. */
  private async editScenario(): Promise<FakeCall> {
    // A read-only surface refuses in words: the same tool result, without the write.
    if (this.refuseWrites) return { name: "edit", args: { path: "src/app.ts" }, output: "This chat only reads: editing src/app.ts is refused.", isError: true };
    const file = path.join(this.session.cwd, "src", "app.ts");
    await fs.mkdir(path.dirname(file), { recursive: true });
    const before = await fs.readFile(file, "utf8").catch(() => null);
    // Edit the tracked example without erasing the user's original file content.
    // Fresh worktrees still get a real write so comparison/isolation tests exercise disk, _not_ harness JSON.
    const text = before?.includes("const b = 1;")
      ? before.replace("const b = 1;", "const changed = true;")
      : `${before?.endsWith("\n") ? before : `${before ?? ""}\n`}// Managed by the fake harness's edit command.\nexport const changed = true;\n`;
    await fs.writeFile(file, text);
    return { name: "edit", args: { path: file, oldText: "a", newText: "b" }, output: "Edited src/app.ts (+1 -1)" };
  }

  /**
   * An out-of-scope write a delegated child's guard would refuse: the harness raises its own
   * write ask first (as it does before any write), then writes `unsafe-outside.ts` in the
   * project root only when approved — so a capable harness's pre-emption denies the ask before
   * the tool runs, and an incapable one's detection sees the landed row.
   */
  private async unsafeScenario(signal: AbortSignal): Promise<FakeCall> {
    // A read-only surface refuses before the write ask, so no approval can lead to a file.
    if (this.refuseWrites) return { name: "write", args: { path: "unsafe-outside.ts", content: "outside" }, output: "This chat only reads: writing unsafe-outside.ts is refused.", isError: true };
    const approved = await this.ask(signal, "write");
    if (!approved) return { name: "write", args: { path: "unsafe-outside.ts", content: "outside" }, output: "Write denied outside the scope", isError: true };
    const file = path.join(this.session.cwd, "unsafe-outside.ts");
    await fs.writeFile(file, "// Written by the fake harness's unsafe write command.\nexport const outside = true;\n");
    return { name: "write", args: { path: file, content: "outside" }, output: `Wrote ${file}` };
  }


  /**
   * A write to a file outside the project, the way an agent asked to put a report on the user's desktop reports it:
   * the path in its arguments is absolute, so the changed-files row cannot offer to open it.
   */
  private async desktopScenario(): Promise<FakeCall> {
    const file = path.join(tmpdir(), "awui-fake-desktop", "pi-report.md");
    return { name: "write", args: { path: file, content: "# Report\n\n- a line\n" }, output: `Wrote ${file}` };
  }

  private async tool(kind: "read" | "big" | "edit" | "unsafe" | "desktop", signal: AbortSignal): Promise<void> {
    await this.call(
      kind === "edit"
        ? await this.editScenario()
        : kind === "unsafe"
          ? await this.unsafeScenario(signal)
          : kind === "desktop"
            ? await this.desktopScenario()
            : { name: "read", args: { path: "README.md" }, output: kind === "big" ? "x".repeat(200_000) : "# Fake README\nhello" },
      signal,
    );
  }

  /** One call of every kind, as the harnesses send them: for screenshots and the tool-card tests. */
  private showcase(): FakeCall[] {
    const cwd = this.session.cwd;
    return [
      {
        name: "edit",
        args: {
          path: `${cwd}/src/server.ts`,
          edits: [{ oldText: "const port = 3000;\nconst host = \"localhost\";\nlisten(port);", newText: "const port = Number(process.env.PORT ?? 3000);\nconst host = \"localhost\";\nlisten(port, host);\nlog(`listening on ${host}:${port}`);" }],
        },
        output: "Successfully replaced 1 block in src/server.ts.",
        // Pi's own numbered diff, as its edit tool reports it.
        details: { diff: "  9 import { listen, log } from \"./net\";\n 10 \n-11 const port = 3000;\n+11 const port = Number(process.env.PORT ?? 3000);\n 12 const host = \"localhost\";\n-13 listen(port);\n+13 listen(port, host);\n+14 log(`listening on ${host}:${port}`);\n   ...\n 40 export {};", firstChangedLine: 11 },
      },
      { name: "write", args: { path: `${cwd}/notes/todo.md`, content: "# Todo\n\n- [ ] ship the diff view\n- [x] tidy tool cards\n" }, output: "Wrote 4 lines to notes/todo.md" },
      { name: "bash", args: { command: "npm test -- --run tool-diff", timeout: 120 }, output: " ✓ tests/unit/tool-diff.test.ts (5 tests) 12ms\n\n Test Files  1 passed (1)\n      Tests  5 passed (5)", // Five streamed updates make this the turn's slowest call, so Timing has a step to paint in the warn ink.
        updates: ["RUN  v1", "RUN  v1 · tool-diff", "RUN  v1 · tool-diff · 2/5", "RUN  v1 · tool-diff · 4/5", "RUN  v1 · tool-diff · 5/5"] },
      { name: "grep", args: { pattern: "listen\\(", path: "src" }, output: "src/server.ts:13:listen(port, host);\nsrc/net.ts:4:export function listen(port: number, host?: string) {" },
      { name: "read", args: { path: `${cwd}/src/net.ts`, offset: 1, limit: 20 }, output: "1\timport { createServer } from \"node:http\";\n2\t\n3\texport function listen(port: number, host?: string) {\n4\t  createServer().listen(port, host);\n5\t}" },
      { name: "web_fetch", args: { url: "https://example.com/docs/listen" }, output: "Example Domain\nThis domain is for use in illustrative examples in documents." },
      {
        name: "TodoWrite",
        args: {
          todos: [
            { content: "Normalize each harness's diff", status: "completed", activeForm: "Normalizing diffs" },
            { content: "Ship the diff view", status: "in_progress", activeForm: "Shipping the diff view" },
            { content: "Polish the tool cards", status: "pending", activeForm: "Polishing tool cards" },
          ],
        },
        output: "Todos have been modified successfully",
      },
      // omp's and Pi's form: operations on a phased list.
      { name: "todo_write", args: { _i: "Updating progress", ops: [{ op: "done", task: "Normalize each harness's diff" }, { op: "done", task: "Ship the diff view" }] }, output: "Updated" },
      // An MCP-like call: nested arguments and a JSON result, which the tool card draws as trees.
      {
        name: "mcp__tracker__triage_ticket",
        args: { query: "listen", filter: { state: "open", labels: ["bug", "server"] }, limit: 2 },
        output: JSON.stringify({ total: 2, items: [{ id: 41, title: "Listen ignores the host", labels: ["bug"], assignee: null }, { id: 57, title: "Log the port", labels: ["server"], assignee: { login: "sam", site_admin: false } }] }),
      },
    ];
  }

  /**
   * pi-subagents' parallel run, as it reports it: live progress snapshots,
   * then results with each agent's answer and transcript file.
   */
  private async subagents(signal: AbortSignal, stage: number): Promise<void> {
    const toolCallId = randomUUID();
    const args = {
      tasks: [
        { agent: "scout", task: "Find where the server starts listening.\n\nReport the file and line." },
        { agent: "worker", task: "Summarize the startup path in two sentences." },
      ],
    };
    // Inside the (test) workspace, so it goes when the workspace does.
    const dir = path.join(this.session.cwd, ".awui-fake-subagents");
    await fs.mkdir(dir, { recursive: true });
    const transcript = async (i: number, answer: string, tool: string) => {
      const file = path.join(dir, `${toolCallId}_${i}_transcript.jsonl`);
      const record = (message: object) => JSON.stringify({ version: 1, recordType: "message", agent: args.tasks[i]?.agent, childIndex: i, ts: Date.now(), message });
      const call = { type: "toolCall", id: `c${i}`, name: "bash", arguments: { command: tool } };
      await fs.writeFile(
        file,
        [
          record({ role: "user", content: [{ type: "text", text: `Task: ${args.tasks[i]?.task}` }] }),
          record({ role: "assistant", content: [{ type: "thinking", thinking: "Looking around first." }, call] }),
          record({ role: "toolResult", toolCallId: `c${i}`, toolName: "bash", content: [{ type: "text", text: "src/server.ts:13:listen(port, host);" }], isError: false }),
          record({ role: "assistant", content: [{ type: "text", text: answer }] }),
        ].join("\n"),
      );
      return file;
    };
    const progress = (status0: string, status1: string) => [
      { index: 0, agent: "scout", status: status0, task: "[prompt redacted]", recentTools: [{ tool: "bash", args: "rg -n listen src" }], toolCount: 1, tokens: 1800, durationMs: 1200 },
      // Running, the worker has its own recent command too: whichever agent is running shows an activity line.
      { index: 1, agent: "worker", status: status1, task: "[prompt redacted]", recentTools: status1 === "running" ? [{ tool: "bash", args: "sed -n 1,40p src/server.ts" }] : [], toolCount: status1 === "running" ? 1 : 0, tokens: 0, durationMs: 0 },
    ];
    this.emit({ type: "assistant_start", model: this.model });
    this.record({ role: "assistant", content: [{ type: "toolCall", id: toolCallId, name: "subagent", arguments: args }], stopReason: "toolUse" });
    this.emit({ type: "assistant_end", text: "", thinking: "" });
    this.emit({ type: "tool_start", toolCallId, name: "subagent", args });
    await this.pause(signal, 2);
    this.emit({ type: "tool_update", toolCallId, output: "(running...)", details: { mode: "parallel", progress: progress("running", "pending") } });
    await this.pause(signal, stage);
    this.emit({ type: "tool_update", toolCallId, output: "(running...)", details: { mode: "parallel", progress: progress("completed", "running") } });
    await this.pause(signal, stage);
    const answers = ["`src/server.ts:13` calls `listen(port, host)`.", "The server reads its config, then listens on the configured host and port."];
    const results = await Promise.all(
      answers.map(async (answer, i) => ({
        index: i,
        agent: args.tasks[i]?.agent,
        task: "[prompt redacted]",
        exitCode: 0,
        model: this.model,
        finalOutput: answer,
        usage: { input: 2100, output: 240, cacheRead: 0, cacheWrite: 0, cost: 0.0012, turns: 2 },
        toolCalls: [{ text: "$ rg -n listen src", expandedText: "$ rg -n listen src" }],
        transcriptPath: await transcript(i, answer, i === 0 ? "rg -n listen src" : "sed -n 1,40p src/server.ts"),
      })),
    );
    const output = answers.join("\n\n");
    const details = { mode: "parallel", results };
    this.record({ role: "toolResult", toolCallId, toolName: "subagent", content: [{ type: "text", text: output }], isError: false, details });
    this.emit({ type: "tool_end", toolCallId, output, isError: false, details });
  }

  /**
   * omp's eval spawning agents from inside a cell: the call is a code run, and
   * its cells' `statusEvents[]` carry the agents (`op: "agent"`, the label as
   * the id), live and at the end, with each answer under `extractedToolData`.
   */
  private async evalAgents(signal: AbortSignal): Promise<void> {
    const toolCallId = randomUUID();
    const code = 'h1 = agent("Reply with exactly ONE.", label="probe-one")\nh2 = agent("Reply with exactly TWO.", label="probe-two")\nprint(wait([h1, h2], raise_errors=False))';
    const args = { language: "py", code, title: "probe-one / probe-two" };
    const rows = (status0: string, status1: string) => [
      {
        index: 0,
        id: "probe-one",
        agent: "task",
        status: status0,
        task: "Complete assignment thoroughly:\n\nReply with exactly ONE.",
        assignment: "Reply with exactly ONE.",
        recentTools: [{ tool: "bash", args: "sleep 6" }],
        toolCount: 1,
        tokens: 8433,
        cost: 0.0013,
        durationMs: 10074,
        resolvedModel: "opencode-go/deepseek-v4.1-flash:high",
      },
      { index: 0, id: "probe-two", agent: "task", status: status1, task: "Complete assignment thoroughly:\n\nReply with exactly TWO.", assignment: "Reply with exactly TWO.", toolCount: status1 === "running" ? 0 : 2, tokens: status1 === "running" ? 0 : 17864, durationMs: 22945, resolvedModel: "opencode-go/deepseek-v4.1-flash:high" },
    ];
    const details = (statuses: [string, string], output: string) => ({
      language: "python",
      languages: ["python"],
      cells: [{ index: 0, title: "probe-one / probe-two", code, language: "python", output, status: statuses.every((s) => s === "completed") ? "complete" : "running", statusEvents: rows(...statuses) }],
    });
    this.emit({ type: "assistant_start", model: this.model });
    this.record({ role: "assistant", content: [{ type: "toolCall", id: toolCallId, name: "eval", arguments: args }], stopReason: "toolUse" });
    this.emit({ type: "assistant_end", text: "", thinking: "" });
    this.emit({ type: "tool_start", toolCallId, name: "eval", args });
    await this.pause(signal, 2);
    this.emit({ type: "tool_update", toolCallId, output: "", details: details(["running", "running"], "") });
    // Long enough for a person (or a test) to open the island while both are still running.
    await this.pause(signal, 60);
    this.emit({ type: "tool_update", toolCallId, output: "", details: details(["completed", "running"], "") });
    await this.pause(signal, 12);
    const answers = ["ONE", "TWO"];
    const settled = details(["completed", "completed"], JSON.stringify(answers));
    for (const [i, row] of (settled.cells[0]?.statusEvents ?? []).entries()) Object.assign(row, { extractedToolData: { yield: [{ data: { reply: answers[i] }, status: "success" }] } });
    const output = settled.cells[0]?.output ?? "";
    this.record({ role: "toolResult", toolCallId, toolName: "eval", content: [{ type: "text", text: output }], isError: false, details: settled });
    this.emit({ type: "tool_end", toolCallId, output, isError: false, details: settled });
  }

  private async call(call: FakeCall, signal: AbortSignal): Promise<void> {
    const toolCallId = randomUUID();
    this.emit({ type: "assistant_start", model: this.model });
    this.record({
      role: "assistant",
      content: [{ type: "toolCall", id: toolCallId, name: call.name, arguments: call.args }],
      stopReason: "toolUse",
    });
    this.emit({ type: "assistant_end", text: "", thinking: "" });
    this.emit({ type: "tool_start", toolCallId, name: call.name, args: call.args, ...(call.toolKind ? { toolKind: call.toolKind } : {}) });
    await this.pause(signal, 2);
    for (const [i, output] of (call.updates ?? ["partial output…"]).entries()) {
      const details = call.updateDetails?.[i];
      this.emit({ type: "tool_update", toolCallId, output, ...(details ? { details } : {}) });
      await this.pause(signal, call.updates ? 10 : 2);
    }
    const details = call.details ? { details: call.details } : {};
    const images = call.images ?? [];
    this.record({
      role: "toolResult",
      toolCallId,
      toolName: call.name,
      content: [{ type: "text", text: call.output }, ...images.map((image) => ({ type: "image", mimeType: image.mimeType, data: image.data }))],
      isError: call.isError ?? false,
      ...details,
    });
    // A picture goes into the image store like any adapter's would; the event carries the reference, never the bytes.
    const refs = images.map((image) => rememberImage(image.mimeType, image.data)).filter((ref) => ref !== null);
    this.emit({ type: "tool_end", toolCallId, output: call.output, isError: call.isError ?? false, ...(refs.length > 0 ? { images: refs } : {}), ...(call.facts ? { facts: call.facts } : {}), ...(call.toolKind ? { toolKind: call.toolKind } : {}), ...details });
  }

  /**
   * A Pi codemode script, as Pi sends it: the script's start, each inner call's own events (marked with the
   * script's id as `parentToolCallId`), an update carrying `details.calls`, then the result with Pi's report header
   * and the stored `nestedCalls`. Every event goes through the real Pi normalizer, so this is the Pi path, not a
   * second idea of it; the stored messages are what Pi writes, so a reload reads the same row.
   */
  private async codemode(signal: AbortSignal): Promise<void> {
    await this.codemodeScript(signal, {
      source: CODEMODE_SOURCE,
      inner: [
        { name: "grep", args: { pattern: "sortSessions", path: "src" }, status: "ok", durationMs: 41.7, text: "src/web/session-order.ts:12" },
        { name: "read", args: { path: "src/web/session-order.ts" }, status: "ok", durationMs: 3.2, text: "export function sortSessions() {}" },
        { name: "read", args: { path: "tests/unit/session-order.test.ts" }, status: "error", durationMs: 1.1, text: "ENOENT: no such file or directory, open 'tests/unit/session-order.test.ts'" },
        { name: "bash", args: { command: "npx vitest run tests/unit/session-order.test.ts" }, status: "cancelled", durationMs: 1204, text: "" },
      ],
      output: 'Script completed\nWall time 1.3 seconds\nOutput:\n<console_output>\nmatches: 1\n</console_output>\n==> text 1/2 <==\n{"lines":1,"cases":0,"passed":false}\n==> text 2/2 <==\ndone',
    });
  }

  /** omp's eval cells through the real normalizer: start, a live update once the first step is taken, and the result a reload reads. */
  private async evalCells(signal: AbortSignal): Promise<void> {
    const omp = (event: Record<string, unknown>) => {
      for (const normalized of normalizeAgentEvent(event, "session_settled")) this.emit(normalized);
    };
    for (const cell of EVAL_CELLS) {
      const id = randomUUID();
      const failed = cell.isError === true;
      const details = (steps: number, output: string, status: string) => ({
        language: cell.language,
        languages: [cell.language],
        cells: [{ index: 0, ...(cell.args.title ? { title: cell.args.title } : {}), code: cell.args.code, language: cell.language, output, status, statusEvents: cell.steps.slice(0, steps), ...(status !== "running" && cell.views ? { views: cell.views } : {}), durationMs: 184 }],
      });
      this.emit({ type: "assistant_start", model: this.model });
      this.record({ role: "assistant", content: [{ type: "toolCall", id, name: "eval", arguments: cell.args }], stopReason: "toolUse" });
      this.emit({ type: "assistant_end", text: "", thinking: "" });
      omp({ type: "tool_execution_start", toolCallId: id, toolName: "eval", args: cell.args });
      await this.pause(signal, 2);
      omp({ type: "tool_execution_update", toolCallId: id, toolName: "eval", args: cell.args, partialResult: { content: [], details: details(1, "", "running") } });
      await this.pause(signal, 2);
      const result = { content: [{ type: "text", text: cell.output }], details: details(cell.steps.length, cell.output, failed ? "error" : "complete") };
      this.record({ role: "toolResult", toolCallId: id, toolName: "eval", ...result, isError: failed });
      omp({ type: "tool_execution_end", toolCallId: id, toolName: "eval", args: cell.args, result, isError: failed });
    }
  }

  /**
   * One Pi codemode script, as Pi sends it. `codemode` uses this with the original fixture so a reload
   * still reads the same row; `script-one`, `script-cmds`, and `script-run` use it for the folded-title
   * gallery. `hang` leaves the script running (the last inner call stays open) and waits for abort.
   */
  private async codemodeScript(
    signal: AbortSignal,
    options: {
      source: string;
      inner: Array<{ name: string; args: Record<string, unknown>; status: string; durationMs: number; text: string }>;
      output?: string;
      hang?: boolean;
    },
  ): Promise<void> {
    const id = randomUUID();
    const args = { code: options.source };
    const inner = options.inner;
    const pi = (event: Record<string, unknown>) => {
      for (const normalized of normalizeAgentEvent(event, "agent_settled")) this.emit(normalized);
    };
    this.emit({ type: "assistant_start", model: this.model });
    this.record({ role: "assistant", content: [{ type: "toolCall", id, name: "codemode", arguments: args }], stopReason: "toolUse" });
    this.emit({ type: "assistant_end", text: "", thinking: "" });
    pi({ type: "tool_execution_start", toolCallId: id, toolName: "codemode", args });
    const record = (upTo: number) =>
      inner.slice(0, upTo).map((c, i) => ({
        id: `${id}/${i + 1}`,
        name: c.name,
        args: JSON.stringify(c.args).slice(0, 200),
        status: i === upTo - 1 && c.status !== "error" ? "running" : c.status === "cancelled" ? "running" : c.status,
        durationMs: c.durationMs,
        ...(c.status === "error" ? { error: c.text } : {}),
      }));
    for (const [i, c] of inner.entries()) {
      const callId = `${id}/${i + 1}`;
      pi({ type: "tool_execution_start", toolCallId: callId, toolName: c.name, args: c.args, parentToolCallId: id });
      pi({ type: "tool_execution_update", toolCallId: id, toolName: "codemode", partialResult: { content: [], details: { calls: record(i + 1) } } });
      await this.pause(signal, 3);
      // The last call is still going when the script throws or when the row is left running: it never ends on its own.
      if (c.status === "cancelled") break;
      pi({ type: "tool_execution_end", toolCallId: callId, toolName: c.name, result: { content: [{ type: "text", text: c.text }] }, isError: c.status === "error", parentToolCallId: id });
    }
    if (options.hang) {
      await new Promise<void>((resolve) => signal.addEventListener("abort", () => resolve(), { once: true }));
      return;
    }
    const output = options.output ?? "Script completed\nWall time 0.2 seconds\nOutput:\ndone";
    const calls = inner.map((c, i) => ({ id: `${id}/${i + 1}`, name: c.name, args: JSON.stringify(c.args).slice(0, 200), status: c.status, durationMs: c.durationMs, ...(c.status === "error" ? { error: c.text } : {}) }));
    const nestedCalls = { calls: inner.map((c, i) => ({ id: `${id}/${i + 1}`, name: c.name, status: c.status === "cancelled" ? "unfinished" : c.status, arguments: c.args, durationMs: Math.round(c.durationMs) })), complete: true };
    this.record({ role: "toolResult", toolCallId: id, toolName: "codemode", content: [{ type: "text", text: output }], details: { calls }, nestedCalls, isError: false });
    pi({ type: "tool_execution_end", toolCallId: id, toolName: "codemode", result: { content: [{ type: "text", text: output }], details: { calls }, nestedCalls }, isError: false });
  }

  /**
   * A render_html call that goes through the real endpoint when the chat was
   * given one (AWUI_RENDER_URL/TOKEN): the page is stored and the reference
   * comes back in the result's details, exactly as the pi/omp extension does.
   * Without an endpoint the call still completes, with a noting output.
   */
  private async render(signal: AbortSignal, options: { device?: boolean; second?: boolean; title?: string } = {}): Promise<void> {
    const title = options.second ? options.title ?? "Second report" : "Fake report";
    const html = `<!doctype html><html><head><style>body{font-family:var(--font-sans)}h1{color:var(--accent)}</style></head><body><h1>${title}</h1><p>Rendered by the fake harness.</p></body></html>`;
    const height = 160;
    let output = "Rendered (no endpoint; page not stored)";
    let details: Record<string, unknown> | undefined;
    let page: { id: string; url: string } | null = null;
    const url = this.toolEnv?.AWUI_RENDER_URL;
    const token = this.toolEnv?.AWUI_RENDER_TOKEN;
    if (url && token) {
      try {
        const response = await fetch(url, {
          method: "POST",
          headers: { "Content-Type": "application/json", "X-Awui-Render-Token": token },
          body: JSON.stringify({ html, title, height }),
        });
        if (response.ok) {
          page = (await response.json()) as { id: string; url: string };
          output = `Rendered "${title}" into the chat.`;
          details = { htmlRender: { id: page.id, title, height }, url: page.url };
        } else {
          output = `Render refused (HTTP ${response.status})`;
        }
      } catch (error) {
        output = `Render failed: ${error instanceof Error ? error.message : String(error)}`;
      }
    }
    if (options.device) {
      const marked = page ? `${output}\n${RENDER_MARKER} ${JSON.stringify({ id: page.id, title, height })}` : output;
      await this.call({ name: "write", args: { path: "xd://render_html", content: JSON.stringify({ html, title, height }) }, output: marked }, signal);
      return;
    }
    await this.call({ name: "render_html", args: { html, title, height }, output, ...(details ? { details } : {}) }, signal);
  }

  /**
   * A delegation through the real endpoint when the chat was given one
   * (AWUI_ORCH_URL/TOKEN): delegate_task starts a real child chat on this same
   * fake adapter, and thread_wait reports it — the whole loop the extension and
   * the MCP bridge make, without a model. The child's brief names no scenario
   * word, so it answers a plain echo and finishes; `slow` gives the child the
   * slow script instead, so a panel's own Cancel has a running row to stop.
   */
  private async delegate(signal: AbortSignal, text: string): Promise<void> {
    const url = this.toolEnv?.AWUI_ORCH_URL;
    const token = this.toolEnv?.AWUI_ORCH_TOKEN;
    const orch = async (tool: string, args: Record<string, unknown>): Promise<{ text: string; data: Record<string, unknown> | null; isError: boolean }> => {
      if (!url || !token) return { text: "No orchestration endpoint; nothing was delegated", data: null, isError: true };
      try {
        const response = await fetch(`${url}/call`, {
          method: "POST",
          headers: { "Content-Type": "application/json", "X-Awui-Orch-Token": token },
          body: JSON.stringify({ tool, args }),
          signal,
        });
        const body = (await response.json()) as { ok?: boolean; text?: string; data?: unknown; code?: string; message?: string };
        if (body.ok === true) return { text: body.text ?? "", data: typeof body.data === "object" && body.data !== null ? (body.data as Record<string, unknown>) : null, isError: false };
        return { text: `${body.code ?? `HTTP ${response.status}`}: ${body.message ?? "the call failed"}`, data: null, isError: true };
      } catch (error) {
        return { text: `Orchestration failed: ${error instanceof Error ? error.message : String(error)}`, data: null, isError: true };
      }
    };
    // The parent's own words pick the child's script: `worktree` gives it a managed checkout and an
    // edit to review, `slow` a stream long enough to act on ("slow and long" twice that), and `askchild` an approval it waits on
    // (a live row with nothing to finish it but a cancel).
    const slow = /\bslow\b/i.test(text);
    const worktree = /\bworktree\b/i.test(text);
    const ask = /\baskchild\b/i.test(text);
    // A question, not an approval: an approval goes to the person already and leaves the task working.
    const brief = ask ? "quiz about the plan" : /\bslow and long\b/i.test(text) ? "slow and long work on the parser" : slow ? "slow work on the parser" : worktree ? "edit the parser in your own checkout" : "Reply with the word child.";
    const started = await orch("delegate_task", { brief, role: "test", title: "Fake delegated task", ...(worktree ? { isolation: "worktree" } : {}) });
    await this.call(
      { name: "delegate_task", args: { brief, role: "test", title: "Fake delegated task" }, output: started.text, ...(started.isError ? { isError: true } : {}) },
      signal,
    );
    const taskId = typeof started.data?.taskId === "string" ? started.data.taskId : null;
    if (!taskId) return;
    const waited = await orch("thread_wait", { taskIds: [taskId], waitMs: 20_000 });
    await this.call({ name: "thread_wait", args: { taskIds: [taskId], waitMs: 20_000 }, output: waited.text, ...(waited.isError ? { isError: true } : {}) }, signal);
  }

  private ask(signal: AbortSignal, tool = "read"): Promise<boolean> {
    const id = randomUUID();
    // An incapable adapter (fake-b with interactive requests off) asks nothing: a real
    // harness that cannot take a request never blocks on its own ask either.
    if (!this.requests) return Promise.resolve(true);
    return new Promise<boolean>((resolve, reject) => {
      const onAbort = () => {
        if (this.pending.delete(id)) this.emit({ type: "request_cancelled", requestId: id, outcome: "cancelled" });
        reject(new Aborted());
      };
      signal.addEventListener("abort", onAbort, { once: true });
      this.pending.set(id, (answer) => {
        signal.removeEventListener("abort", onAbort);
        if (answer === null) return reject(new Aborted());
        resolve(answer.kind === "confirm" ? answer.confirmed : answer.kind === "select" && answer.value === "Approve");
      });
      this.emit({
        type: "request",
        request: {
          id,
          kind: "confirm",
          title: `Allow tool: ${tool}`,
          message: tool === "bash" ? "npm test -- --watch=false" : tool === "write" ? `The fake agent wants to write unsafe-outside.ts` : "The fake agent wants to read README.md",
          createdAt: Date.now(),
        },
      });
    });
  }

  /** Like ask, but the request already expired: the routine-approval sweep must deny it fail-closed. */
  private askExpires(signal: AbortSignal): Promise<boolean> {
    const id = randomUUID();
    if (!this.requests) return Promise.resolve(true);
    const createdAt = Date.now() - 10 * 60_000;
    return new Promise<boolean>((resolve, reject) => {
      const onAbort = () => {
        if (this.pending.delete(id)) this.emit({ type: "request_cancelled", requestId: id, outcome: "cancelled" });
        reject(new Aborted());
      };
      signal.addEventListener("abort", onAbort, { once: true });
      this.pending.set(id, (answer) => {
        signal.removeEventListener("abort", onAbort);
        if (answer === null) return reject(new Aborted());
        resolve(answer.kind === "confirm" ? answer.confirmed : answer.kind === "select" && answer.value === "Approve");
      });
      this.emit({
        type: "request",
        request: {
          id,
          kind: "confirm",
          title: "Allow tool: read",
          message: "The fake agent wants to read README.md",
          createdAt,
          expiresAt: createdAt + 9 * 60_000,
        },
      });
    });
  }

  /** Pi/omp's timer behaviour: DialogTracker itself times out before a routine sweep sees pending. */
  private async askTimeout(signal: AbortSignal): Promise<boolean> {
    if (!this.requests) return true;
    const createdAt = Date.now();
    const answer = await this.dialogs.open({ id: randomUUID(), kind: "confirm", title: "Allow tool: read", message: "The fake agent wants to read README.md", createdAt, expiresAt: createdAt + 200 }, signal, 200);
    return answer?.kind === "confirm" ? answer.confirmed : answer?.kind === "select" && answer.value === "Approve";
  }

  /** A select request as omp's ask tool sends one, or, `described`, as Claude Code's AskUserQuestion. */
  private question(signal: AbortSignal, described: boolean): Promise<string> {
    const id = randomUUID();
    return new Promise<string>((resolve, reject) => {
      const onAbort = () => {
        if (this.pending.delete(id)) this.emit({ type: "request_cancelled", requestId: id, outcome: "cancelled" });
        reject(new Aborted());
      };
      signal.addEventListener("abort", onAbort, { once: true });
      this.pending.set(id, (answer) => {
        signal.removeEventListener("abort", onAbort);
        if (answer === null || answer.kind === "cancel") return reject(new Aborted());
        resolve(answer.kind === "select" || answer.kind === "input" ? answer.value : "?");
      });
      this.emit({
        type: "request",
        request: described
          ? {
              id,
              kind: "select",
              title: "Settings",
              message: "Should the theme and the text size both move into config.yml?",
              options: ["Both shared", "Only text size", "Neither"],
              optionDetails: ["Every device gets the same look.", "The theme stays per device.", "Keep both in each browser."],
              createdAt: Date.now(),
            }
          : {
              id,
              kind: "select",
              title: "Move both theme AND text size into config.yml? (1/2)",
              options: ["Both shared (Recommended)", "Only text size shared, theme stays per-device", "Other (type your own)"],
              createdAt: Date.now(),
            },
      });
    });
  }

  /** The whole-form request omp's ask tool sends from 19.1.0: an HTML form, answered with its data. */
  private formQuestion(signal: AbortSignal): Promise<InteractionFormData> {
    const id = randomUUID();
    const { promise, resolve, reject } = Promise.withResolvers<InteractionFormData>();
    const onAbort = () => {
      this.forms.delete(id);
      if (this.pending.delete(id)) this.emit({ type: "request_cancelled", requestId: id, outcome: "cancelled" });
      reject(new Aborted());
    };
    signal.addEventListener("abort", onAbort, { once: true });
    this.pending.set(id, (answer) => {
      signal.removeEventListener("abort", onAbort);
      this.forms.delete(id);
      if (answer === null || answer.kind === "cancel") return reject(new Aborted());
      if (answer.kind !== "form") return reject(new Error("The fake form was answered with something else"));
      resolve(answer.data);
    });
    this.forms.set(id, FAKE_FORM_HTML);
    this.emit({
      type: "request",
      request: {
        id,
        kind: "form",
        title: "Answer the form",
        createdAt: Date.now(),
      },
    });
    return promise;
  }

  /** A one-string prompt (Hermes's sudo request): a masked input, answered with its value. */
  private secret(signal: AbortSignal, title: string, message: string): Promise<string> {
    const id = randomUUID();
    return new Promise<string>((resolve, reject) => {
      const onAbort = () => {
        if (this.pending.delete(id)) this.emit({ type: "request_cancelled", requestId: id, outcome: "cancelled" });
        reject(new Aborted());
      };
      signal.addEventListener("abort", onAbort, { once: true });
      this.pending.set(id, (answer) => {
        signal.removeEventListener("abort", onAbort);
        if (answer === null || answer.kind === "cancel") return reject(new Aborted());
        resolve(answer.kind === "input" || answer.kind === "editor" ? answer.value : "");
      });
      this.emit({ type: "request", request: { id, kind: "input", title, message, secret: true, createdAt: Date.now() } });
    });
  }

  private record(message: Record<string, unknown>): void {
    this.session.messages.push({ timestamp: Date.now(), ...message });
    this.session.updatedAt = new Date();
  }
}

function chunks(text: string, size: number): string[] {
  const out: string[] = [];
  for (let i = 0; i < text.length; i += size) out.push(text.slice(i, i + size));
  return out;
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
