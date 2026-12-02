// atui's screen: a side panel on the left (Sessions and Info tabs, folding to
// a rail), the conversation and composer beside it, and no status bar: the
// composer's footer carries the vim style's mode, a waiting leader, a lost
// connection, and a passing hint; dialogs over it all. Two keybind styles,
// switched with C-x v (or SPC v in vim's) and remembered: the Emacs chords
// (C- is Ctrl, M- is Alt; C-k commands, C-r history, M-h/M-m/M-t the harness,
// model, and thinking pickers, C-x then a letter for the rest, which a
// which-key panel lists), or vim's NORMAL-first keys (j/k with counts, gg/G,
// {/}, gt tabs, : commands, / history, Space for the same action panel, i to
// type). Both styles: PageUp/PageDown scroll, Esc Esc stops the agent, C-c
// clears, stops, or (twice) quits. Jumps of more than a line glide; C-x g is
// glass mode (no fills, the terminal's background shows through); background
// sessions' news toasts in the corner, and the terminal's title and tab
// progress follow the chat.
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmdirSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { createEffect, createMemo, createResource, createSignal, For, on, onCleanup, Show } from "solid-js";
import type { ScrollBoxRenderable, TextareaRenderable } from "@opentui/core";
import { AGENT_STATUS_WORDS, agentStatusText } from "../../web/agent-status.js";
import { useKeyboard, useRenderer, useTerminalDimensions } from "@opentui/solid";
import type { BranchInfo, ChatSearch, CheckpointComparison, RaceCleanupResult, RaceFileDiff, RaceSummary, RaceWinnerResult, CheckpointPoint, FileView, RunResult, WorkspaceInfo, WorktreeInfo } from "../../shared/protocol.js";
import { runnable } from "../../web/code-blocks.js";
import { codeBlocks, quoteText, runForMessage, runStatus } from "../assist.js";
import { RunOutput } from "./runout.js";
import type { HarnessStatus, UserItem } from "../../shared/protocol.js";
import type { PaletteItem } from "../../web/palette.js";
import { isBusy } from "../../web/session-groups.js";
import { atuiColumn, chatWidthLabel, CHAT_WIDTHS, nextChatWidth } from "../../shared/chat-width.js";
import { ago, clip, foldLabel, STATUS_LABEL, tokens } from "../format.js";
import { spendWords, fitFooter } from "../footer.js";
import { tick } from "./ticker.js";
import { actionKeys, leader, leaderPrefix, LEADER_KEYS, VIM_HELP, type KeybindStyle } from "../keys.js";
import { harnessGlyph } from "../neat.js";
import type { Atui } from "../state.js";
import { terminalState, type TerminalState } from "../terminal.js";
import { accentOf, dimmed } from "../theme.js";
import { Composer } from "./composer.js";
import { AtuiContext, ThemeOverride, useAtui, useTheme } from "./context.js";
import { glideBy, glideTo, Shimmer } from "./fx.js";
import { sparkline } from "../fx.js";
import { findTurns } from "../../web/find.js";
import { turnMarkdown } from "../../web/turn-markdown.js";
import { SwitchGhost } from "./ghost.js";
import { Picker, type PickerItem, type PreviewText } from "./picker.js";
import { canCopy, cannotCopyReason, HANDOFF_LABELS, HANDOFF_SHORT_HINTS, HANDOFF_WRITTEN_CHOOSE, HANDOFF_WRITTEN_ROW, handoffWrittenRow, handoffSource, howFor, limitedHarnessNames, planWriter, writerHarnesses, type HandoffHow } from "../../shared/handoff.js";
import { presetName, presetWords, type Preset } from "../presets.js";
import { CLEANUP_WORD, STATUS_WORD, loserState } from "../../web/race-words.js";
import { RequestCard } from "./request.js";
import { RAIL_WIDTH, Sidebar, SidebarRail, type SidebarTab } from "./sidebar.js";
import { Splash } from "./splash.js";
import { TabBar } from "./tabbar.js";
import { UndoDialog } from "./undo.js";
import { BoardView } from "./board.js";
import { TeamView } from "./team.js";
import { DelegatedView } from "./delegated.js";
import { ContextRailView } from "./rail.js";
import { ReviewView } from "./review.js";
import { GitView } from "./git.js";
import { TerminalView } from "./terminal.js";
import { GitHubView } from "./github.js";
import { collectChanges } from "../../web/review.js";
import { Toasts } from "./toasts.js";
import { callMark, Transcript } from "./transcript.js";
import { iconSet, setIconSet, type IconSet } from "../icons.js";
import type { ToolKindChip } from "../../web/tool-kinds.js";
import { WhichKey } from "./whichkey.js";
import { turnOffset, vimKey, pushJump, type Jump } from "../vim.js";
import { buildTurns, turnOfTool } from "../../web/turns.js";
import { atLabel, turnWaterfall } from "../../web/waterfall.js";
import { cacheShare, dollars, shortTokens, tokensOf } from "../../web/usage.js";

type Dialog = "palette" | "handoff" | "handoff-model" | "handoff-writer" | "handoff-writer-model" | "timeline" | "files" | "worktrees" | "compare" | "race" | "branches" | "presets" | "preset-save" | "models" | "harness" | "thinking" | "permission" | "queue" | "timing" | "usage" | "history" | "find" | "chats" | "run" | null;

/**
 * The palette's headings, as Tern's palette groups its commands (Chats, Agent, View, Project, More): a flat list of
 * forty actions under one "Actions" word gave no way to scan it. An id not named here is "More".
 */
const PALETTE_GROUPS: Record<string, string> = {
  new: "Chats", "new-tab": "Chats", "next-tab": "Chats", "prev-tab": "Chats", "close-tab": "Chats", history: "Chats", find: "Chats", queue: "Chats", timing: "Chats", "copy-answer": "Chats", "copy-turn": "Chats", sessions: "Chats",
  retry: "Chats", edit: "Chats", undo: "Chats", fork: "Chats", branches: "Chats", "put-back": "Chats", quote: "Chats",
  stop: "Agent", review: "Agent", board: "Agent", team: "Agent", delegated: "Agent", "active-work": "Agent", run: "Agent", compact: "Agent",
  model: "Agent", thinking: "Agent", permission: "Agent", "refresh-models": "Agent", harness: "Agent", presets: "Agent",
  sidebar: "View", panel: "View", work: "View", thoughts: "View", keybinds: "View", glass: "View", icons: "View",
  git: "Project", github: "Project", usage: "Project", compare: "Project", race: "Project",
};
/** The headings' order; Tabs, Sessions and the thinking levels keep their own and follow. */
const PALETTE_ORDER = ["Chats", "Tabs", "Agent", "View", "Project", "More"];

const TWICE_MS = 1200;
/** A session that opens within this shows at once; one that takes longer gets the ghost thread meanwhile. */
const GHOST_AFTER_MS = 50;

/** The chat's own figures under a full-pane view (review, board, delegated work, …), where the composer's footer is not drawn: how full the context is, and what the run has used, so the one number to know before the next send never goes. Whole segments leave under a narrow pane, least important first, as the composer's footer does — never a mid-word cut. */
function Instruments() {
  const app = useAtui();
  const t = useTheme();
  const size = useTerminalDimensions();
  const ctx = () => {
    const c = app.chat()?.context;
    if (c?.percent == null) return "";
    return `ctx ${Math.round(c.percent)}%`;
  };
  // The window's own size beside the share, as the composer's footer draws it: the same figures, the same ranks, so the same ones leave first.
  const win = () => {
    const c = app.chat()?.context;
    return c?.tokens != null && c.window ? `${tokens(c.tokens)}/${tokens(c.window)}` : "";
  };
  const tokensText = () => {
    const usage = app.chat()?.usage;
    return usage && usage.input + usage.cachedInput + usage.output > 0 ? `in ${tokens(usage.input + usage.cachedInput)} · out ${tokens(usage.output)}` : "";
  };
  const spendText = () => spendWords(app.chat()?.usage);
  // The same ranks the composer's footer uses, so the same figures leave first: the run's tokens, then the spend, then the window beside the share, never the share itself.
  const kept = () =>
    fitFooter(
      [
        { id: "tokens", width: tokensText().length, rank: 7 },
        { id: "spend", width: spendText().length, rank: 5.5 },
        { id: "ctx", width: ctx().length, rank: 1 },
        { id: "win", width: win().length, rank: 1 },
      ],
      Math.max(0, size().width - 4),
    );
  const words = () => [kept().has("win") && win(), kept().has("ctx") && ctx(), kept().has("tokens") && tokensText(), kept().has("spend") && spendText()].filter(Boolean).join(" · ");
  return (
    <Show when={words()}>
      <box flexShrink={0} flexDirection="row" justifyContent="flex-end" paddingLeft={2} paddingRight={2}>
        <text selectable={false} fg={t().muted} wrapMode="none" truncate>{words()}</text>
      </box>
    </Show>
  );
}

export function App(p: {
  app: Atui;
  onExit: () => void;
  keybinds?: KeybindStyle;
  onKeybinds?: (style: KeybindStyle) => void;
  onGlass?: (on: boolean) => void;
  /** The icon set was switched from the palette (remembered by main.tsx). */
  onIcons?: (set: IconSet) => void;
  /** The presets list changed (saved or dropped); main.tsx remembers it. */
  onPresets?: (list: Preset[]) => void;
  showThoughts: boolean;
  onShowThoughts: (on: boolean) => void;
  /** The terminal's title and progress indicator changed (none in tests). */
  onTerminal?: (state: TerminalState) => void;
}) {
  const app = p.app;
  const t = app.theme;
  const size = useTerminalDimensions();
  const [sidebar, setSidebar] = createSignal(size().width >= 110);
  /** The pinned plan row opened into its steps (a click on it), and how many it lists. */
  const [planOpen, setPlanOpen] = createSignal(false);
  const PLAN_ROWS = 6;
  const [sideTab, setSideTab] = createSignal<SidebarTab>("sessions");
  const [focus, setFocus] = createSignal<"composer" | "sidebar">("composer");
  const [dialog, setDialog] = createSignal<Dialog>(null);
  // The chip under a prompt asks for the Timing picker through the state; the dialog is this screen's.
  createEffect(() => {
    if (app.timingFor() !== null) setDialog("timing");
  });
  // The work shows, as neat-render draws it (nothing folds); C-x e folds every turn to its line.
  const thoughts = () => p.showThoughts;
  const [showWork, setShowWork] = createSignal(true);
  const [compactChoice, setCompactChoice] = createSignal<boolean | null>(null);
  const [reviewing, setReviewing] = createSignal(false);
  /** The delegated work panel, opened on one worker when a rail row named it. */
  const [delegated, setDelegated] = createSignal<{ taskId?: string } | null>(null);
  const [rail, setRail] = createSignal(false);
  const [board, setBoard] = createSignal(false);
  /** The Team view: the bots on any harness, each with its threads (read-only). */
  const [team, setTeam] = createSignal(false);
  /** The git panel: the project's status, staging, and commits (C-x u). */
  const [gitting, setGitting] = createSignal(false);
  const [shell, setShell] = createSignal(false);
  /** The GitHub panel: the project's PR, its checks, and its stack (C-x p). */
  const [hubbing, setHubbing] = createSignal(false);
  /** A command run from an answer (C-x x), and what it gave once done. */
  const [running, setRunning] = createSignal<{ command: string; result: RunResult | null } | null>(null);
  const renderer = useRenderer();
  const [hint, setHint] = createSignal<string | null>(null);
  /** C-x was pressed: the which-key panel is open and the next key is a command. */
  const [leaderOn, setLeaderOn] = createSignal(false);
  const [keybinds, setKeybinds] = createSignal<KeybindStyle>(p.keybinds ?? "emacs");
  const [mode, setMode] = createSignal<"insert" | "normal">(p.keybinds === "vim" ? "normal" : "insert");
  const normal = () => keybinds() === "vim" && mode() === "normal";
  /** Keys typed toward a NORMAL command so far: a count, a `g`, `z` or `Z`. */
  let vimPending = "";
  /** The jumplist: reading positions left behind by jumps, and where in them we are. */
  let jumps: Jump[] = [];
  let jumpAt = -1;
  let lastCtrlC = 0;
  let lastEsc = 0;
  let hintTimer: ReturnType<typeof setTimeout> | undefined;
  let composer: TextareaRenderable | undefined;
  let scroller: ScrollBoxRenderable | undefined;

  const flash = (text: string, ms = 2500) => {
    clearTimeout(hintTimer);
    setHint(text);
    hintTimer = setTimeout(() => setHint(null), ms);
  };
  onCleanup(() => clearTimeout(hintTimer));

  createEffect(on(app.presets, (list) => p.onPresets?.(list), { defer: true }));

  // The session being opened, once it has taken long enough to be worth a screen of its own.
  const [ghost, setGhost] = createSignal<{ title: string; harnessId: string } | null>(null);
  let ghostTimer: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on(app.opening, (target) => {
      clearTimeout(ghostTimer);
      if (!target) return setGhost(null);
      ghostTimer = setTimeout(() => setGhost(target), GHOST_AFTER_MS);
    }),
  );
  onCleanup(() => clearTimeout(ghostTimer));

  const pending = createMemo(() => app.chat()?.pending[0] ?? null);
  const hasPrompt = createMemo(() => app.chat()?.items.some((i) => i.kind === "user") ?? false);
  const sideWidth = () => Math.min(36, Math.max(26, Math.floor(size().width * 0.24)));
  /**
   * The conversation's column: config.yml's `chat_width` (comfortable 104, wide 160, full the
   * content) inside what the side panel leaves, minus the transcript's 2+2 padding. The composer's
   * card, its menus, and an approval card draw at it; the footer under them stays the pane's status line.
   */
  const column = () => atuiColumn(app.boot()?.ui.chatWidth ?? null, size().width - (sidebar() ? sideWidth() : RAIL_WIDTH) - 4);

  // A run that ends: git and limits may have moved.
  createEffect(
    on(
      () => app.chat()?.status,
      (status, before) => {
        if (before && isBusy(before) && !isBusy(status)) {
          void app.refreshGit();
          void app.refreshLimits();
        }
      },
    ),
  );

  // History is read fresh when it opens: chats started since the last poll belong in it.
  createEffect(
    on(dialog, (d) => {
      if (d === "history") void app.refreshSessions();
    }),
  );

  /** Text for the message, after what is in the composer, which then has the focus. */
  const appendToComposer = (text: string) => {
    if (!composer) return;
    const now = composer.plainText.trimEnd();
    composer.setText(now ? `${now}\n\n${text}` : text);
    composer.gotoBufferEnd();
    leave();
  };

  /** M-q: the text selected with the mouse, into the message as a quote. */
  const quoteSelection = () => {
    const text = renderer.getSelection()?.getSelectedText().trim() ?? "";
    if (!text) return flash("Select text with the mouse first, then M-q quotes it");
    renderer.clearSelection();
    appendToComposer(`${quoteText(text)}\n\n`);
    flash("Quoted into your message");
  };
  // A selection made: say what it is good for.
  const onSelection = () => {
    if (renderer.getSelection()?.getSelectedText().trim()) flash("M-q quotes the selection into your message");
  };
  renderer.on("selection", onSelection);
  onCleanup(() => renderer.off("selection", onSelection));

  /** The one-line shell commands in the chat's recent answers, newest first, each once. */
  const runnables = () => {
    const c = app.chat();
    const seen = new Set<string>();
    const out: Array<{ command: string; shell: Parameters<typeof app.runCommand>[1] }> = [];
    const answers = (c?.items ?? []).filter((i) => i.kind === "assistant" && i.text.includes("```")).slice(-6).reverse();
    for (const a of answers) {
      for (const block of codeBlocks((a as { text: string }).text)) {
        const run = runnable(block.lang, block.code);
        if (run && !seen.has(run.command)) {
          seen.add(run.command);
          out.push(run);
        }
      }
    }
    return out.slice(0, 20);
  };
  const runOne = async (command: string, shell: Parameters<typeof app.runCommand>[1]) => {
    setRunning({ command, result: null });
    const result = await app.runCommand(command, shell);
    if (!result) return setRunning(null);
    setRunning((r) => (r && r.command === command ? { command, result } : r));
  };

  /** Bring a tool call's turn into view: the rail's run and job rows open the call they came from. */
  const revealTool = (toolId: string) => {
    const c = app.chat();
    if (!c || !scroller) return flash("No transcript to show that call in");
    const index = turnOfTool(buildTurns(c.items, c.status, c.runStartedAt), toolId);
    if (index === null) return flash("That call is no longer in this chat's transcript");
    // A call the reader cannot see is one inside folded work: show the work, then go to its turn.
    setShowWork(true);
    const tops = scroller.content.getChildren().map((child) => (child as { y: number }).y);
    const y = tops[index];
    if (y !== undefined) glideTo(scroller, y);
  };

  // Where an action that finished elsewhere leaves the keys: typing, or (in the
  // vim style) back in NORMAL, the mode the reader was in.
  const leave = (into: "insert" | "keep" = "insert") => {
    const to = into === "keep" && keybinds() === "vim" ? "normal" : "insert";
    setMode(to);
    setFocus("composer");
    if (to === "insert") composer?.focus();
    else composer?.blur();
  };

  /** NORMAL mode: Esc's way out of the composer, keys for moving instead of typing. */
  const toNormal = () => {
    setMode("normal");
    vimPending = "";
    composer?.blur();
    // With no status bar to keep it on screen, NORMAL's keys show for a moment as it starts.
    flash(VIM_HELP, 4000);
  };

  const half = () => Math.max(3, Math.floor(size().height / 2));
  // A jump leaves where it came from on the jumplist, so Ctrl+O can come back (Ctrl+I forward again).
  const mark = () => {
    if (scroller) ({ list: jumps, at: jumpAt } = pushJump(jumps, jumpAt, scroller.scrollTop));
  };
  const runVim = (action: NonNullable<ReturnType<typeof vimKey>["action"]>) => {
    switch (action.kind) {
      case "scroll":
        return scroller?.scrollBy(action.lines);
      case "half":
        return glideBy(scroller, action.dir * half());
      case "page":
        return glideBy(scroller, action.dir * Math.max(3, size().height - 6));
      case "top":
        mark();
        return glideTo(scroller, 0);
      case "bottom":
        mark();
        return glideTo(scroller, scroller?.scrollHeight ?? 0);
      case "turn": {
        if (!scroller) return;
        const tops = scroller.content.getChildren().map((c) => (c as { y: number }).y);
        const by = turnOffset(tops, scroller.viewport.y, action.count);
        if (by !== null) {
          mark();
          glideBy(scroller, by);
        }
        return;
      }
      // zz: the turn being read moves to the middle of the view, vim's way of settling a long scroll.
      case "view": {
        const box = scroller;
        if (!box) return;
        const tops = box.content.getChildren().map((c) => (c as { y: number }).y);
        const at = tops.find((y) => y >= box.viewport.y) ?? box.viewport.y;
        return glideTo(box, at - box.viewport.height / 2);
      }
      case "folds":
        return setShowWork(action.open);
      case "insert":
        // o is vim's "open below": a new chat of one's own, straight into INSERT.
        if (action.open) app.newChat();
        return leave();
      case "sidebar":
        setSidebar(true);
        setFocus("sidebar");
        return;
      // l from the session list is the other half of vim's h/l pair, handled in the sidebar itself.
      case "leave":
        return;
      case "tab": {
        const { tabs } = app.tabs();
        if (action.to !== undefined) {
          if (action.to < tabs.length) void app.switchTab(action.to);
        } else app.stepTab(action.step === -1 ? -1 : 1);
        return;
      }
      case "closeTab": {
        const { tabs, active } = app.tabs();
        if (active < 0 || tabs.length === 0) return flash("No tab to close");
        app.closeTab(active);
        return;
      }
      case "quit":
        return p.onExit();
      case "leader":
        setHint(null);
        return setLeaderOn(true);
      case "jump": {
        const dir: -1 | 1 = action.dir;
        const at = jumpAt + dir;
        if (at < 0 || at >= jumps.length) return flash(dir < 0 ? "Already where the jumps began" : "Already the newest jump");
        jumpAt = at;
        return glideTo(scroller, (jumps[at] as Jump).y);
      }
      case "palette":
        return setDialog("palette");
      case "history":
        return setDialog("history");
    }
  };

  /** Sets the shared chat width (config.yml's chat_width) and says which; a server that refuses it (a limited session) leaves its reason in the banner. */
  const pickWidth = async (width: (typeof CHAT_WIDTHS)[number]) => {
    if (await app.setChatWidth(width)) flash(`Chat width: ${chatWidthLabel(width)}`);
  };

  /** The draft in the user's own editor ($VISUAL, else $EDITOR): the screen is handed over, the file read back into the composer when the editor exits. For prompts too long to shape in a box. */
  const editDraft = async () => {
    const editor = process.env.VISUAL || process.env.EDITOR;
    if (!editor) return flash("Set $VISUAL or $EDITOR to edit a draft in it");
    if (!composer) return;
    const dir = mkdtempSync(path.join(tmpdir(), "atui-draft-"));
    const file = path.join(dir, "prompt.md");
    writeFileSync(file, composer.plainText, { mode: 0o600 });
    // Without a terminal on stdout (the test renderer draws to memory) there is no screen to hand over; the editor still runs.
    const handed = Boolean(process.stdout.isTTY) && (await renderer.suspend().then(() => true, () => false));
    // The file path is a positional argument, never spliced into the command; the editor may carry its own flags ("code -w").
    const ran = spawnSync("sh", ["-c", `${editor} "$1"`, "sh", file], { stdio: "inherit" });
    if (handed) await renderer.resume();
    try {
      if (ran.status === 0) composer.setText(readFileSync(file, "utf8").replace(/\n+$/, ""));
      else flash("The editor exited with an error; the draft is unchanged");
    } finally {
      unlinkSync(file);
      rmdirSync(dir);
    }
    composer.focus();
  };

  const runLeader = (name: string) => {
    switch (name) {
      case "b":
        setSidebar(!sidebar());
        if (!sidebar()) leave();
        return;
      case "s":
        setSidebar(true);
        setSideTab("sessions");
        setFocus("sidebar");
        composer?.blur();
        return;
      case "i":
        // Info is a tab of the side panel: C-x i shows it, and again goes back to the sessions.
        if (sidebar() && sideTab() === "info") return setSideTab("sessions");
        setSidebar(true);
        return setSideTab("info");
      case "n":
        app.newChat();
        return leave();
      case "a":
        app.newChat({ newTab: true });
        return leave();
      case "]":
        return app.stepTab(1);
      case "[":
        return app.stepTab(-1);
      case "w": {
        const { tabs, active } = app.tabs();
        if (active < 0 || tabs.length === 0) return flash("No tab to close");
        app.closeTab(active);
        return leave();
      }
      case "r":
        return setDialog("history");
      case "m":
        return setDialog("models");
      case "h":
        return setDialog("harness");
      case "t":
        return setDialog("thinking");
      case "c":
        return void app.compact();
      case "x":
        if (runnables().length === 0) return flash("No one-line shell command in the recent answers to run");
        return setDialog("run");
      case "d":
        if (!app.chat()) return flash("No chat to review");
        return setReviewing(true);
      case "j":
        if (!app.chat()) return flash("No chat to show delegated work for");
        return setDelegated({});
      case "k":
        return setBoard(true);
      case "T":
        return setTeam(true);
      case "p":
        if (!app.chat()) return flash("No chat for active work yet");
        return setRail(true);
      case "o":
        p.onShowThoughts(!thoughts());
        flash(thoughts() ? `Reasoning visible (${leader("o", keybinds())} folds)` : `Reasoning folded (${leader("o", keybinds())} shows)`);
        return;
      case "u": {
        setGitting(true);
        void app.openGit();
        return;
      }
      case "z":
        if (!app.putBackable()) return flash("Nothing to put back: no files were undone here");
        return void app.putBack();
      case "f":
        setCompactChoice((v) => !(v ?? (app.chat()?.context?.percent ?? 0) >= 80));
        return;
      case "e":
        return setShowWork(!showWork());
      case "v": {
        const next: KeybindStyle = keybinds() === "vim" ? "emacs" : "vim";
        setKeybinds(next);
        p.onKeybinds?.(next);
        setMode(next === "vim" ? "normal" : "insert");
        if (next === "vim") composer?.blur();
        else composer?.focus();
        return flash(next === "vim" ? "Vim keybinds: NORMAL keys, SPC for actions, i to type (SPC v back)" : "Emacs keybinds: C-x for the rest (C-x v back to vim)");
      }
      case "g": {
        const on = !app.glass();
        app.setGlass(on);
        p.onGlass?.(on);
        return flash(on ? "Glass on: the terminal's background shows through" : "Glass off");
      }
      case "l":
        return void pickWidth(nextChatWidth(app.boot()?.ui.chatWidth ?? null));
      case "q":
        return p.onExit();
      default:
        flash(`${leader(name, keybinds())} is undefined`);
    }
  };

  useKeyboard((key) => {
    if (dialog() || app.undoTurn() !== null || reviewing() || running() || delegated() !== null || rail() || board() || team() || gitting() || hubbing() || shell()) return;
    if (key.meta && !key.ctrl && key.name === "q") {
      key.preventDefault();
      return quoteSelection();
    }
    // After the leader (C-x in the Emacs style, Space in vim's): the next key is a command;
    // Esc or C-g (or the leader again) cancels, as in Emacs.
    if (leaderOn()) {
      key.preventDefault();
      setLeaderOn(false);
      if (key.name === "escape" || (key.ctrl && (key.name === "g" || key.name === "x"))) return;
      if (key.ctrl || key.meta) return flash(`${leader(`${key.ctrl ? "C-" : "M-"}${key.name}`, keybinds())} is undefined`);
      // A shifted letter arrives as its lowercase name with the capital in its sequence ("T"): the
      // leader table names every key as it is pressed, so Team's C-x T reads T.
      return runLeader(key.shift && key.sequence.length === 1 ? key.sequence : key.name);
    }
    // Vim's keys: Esc leaves INSERT for NORMAL; in NORMAL the keys move and act.
    // The Emacs chords below are off in this style, but the universal keys (PageUp/Down,
    // C-c, the double-Esc stop) still see everything that falls through.
    if (keybinds() === "vim" && focus() === "composer" && !pending()) {
      if (key.ctrl && key.name === "x") {
        key.preventDefault();
        if (normal()) flash("Vim keybinds: Space is the leader, : the commands");
        return;
      }
      if (mode() === "insert") {
        // A bare "/command" being typed has the command menu open: its Esc closes that first,
        // and an edit of a past prompt keeps Esc for cancelling the edit.
        const menuOpen = app.editing() !== null || /^\/\S*$/.test(composer?.plainText ?? "");
        if (key.name === "escape" && !key.ctrl && !key.meta && !menuOpen) {
          key.preventDefault();
          toNormal();
          if (app.busy()) {
            lastEsc = Date.now();
            flash("NORMAL · Esc again to stop the agent");
          }
        }
        // Anything else types into the composer; the Emacs chords below are off in
        // this style, so only the universal keys see it.
      } else if (key.name !== "escape") {
        const { action, pending: next } = vimKey(key, vimPending);
        vimPending = next;
        if (action) {
          key.preventDefault();
          return runVim(action);
        }
        // A count or a `g`/`z`/`Z` waiting for its second key; a stray letter moves nothing either.
        if (next || (!key.ctrl && key.sequence.length <= 1)) return key.preventDefault();
      }
    }
    if (key.ctrl && key.name === "x") {
      key.preventDefault();
      setHint(null);
      return setLeaderOn(true);
    }
    // C-s: find in chat, in both styles (a ctrl chord, so vim's NORMAL keys are untouched).
    if (key.ctrl && !key.meta && key.name === "s" && app.chat()) {
      key.preventDefault();
      return setDialog("find");
    }
    // M-e: the draft in $VISUAL / $EDITOR, in both styles (a meta chord, so typed letters and vim's keys are untouched).
    if (key.meta && !key.ctrl && key.name === "e" && focus() === "composer") {
      key.preventDefault();
      return void editDraft();
    }
    // Shift+Tab: the next permission mode, as Claude Code's does; the footer's chip changes in place and a flash names it.
    if (key.shift && !key.ctrl && !key.meta && key.name === "tab" && focus() === "composer" && !dialog() && !pending()) {
      const c = app.chat();
      // A mode marked as cautious (it runs everything unasked) is never one keypress away: the picker chooses it on purpose.
      const modes = c?.capabilities.supportsPermissionMode ? (c.config.permissionModes ?? []).filter((m) => !m.caution || m.id === c.config.permissionMode) : [];
      if (c && modes.length > 1) {
        key.preventDefault();
        const next = modes[(modes.findIndex((m) => m.id === c.config.permissionMode) + 1) % modes.length];
        if (next) {
          void app.configure({ permissionMode: next.id });
          return flash(`Permission mode: ${next.label}`);
        }
      }
    }
    // M-n / M-p: step through the turns the last find matched (a meta chord, so no typed letter or vim key is touched).
    if (key.meta && !key.ctrl && (key.name === "n" || key.name === "p") && landed()) {
      key.preventDefault();
      if (stepFind(key.name === "n" ? 1 : -1)) return;
    }
    // Esc puts the find's marks away (the palette's "Clear find marks" is the same): in Vim style only outside the composer, where Esc leaves INSERT.
    if (key.name === "escape" && !key.ctrl && !key.meta && landed() && !pending() && (keybinds() === "emacs" || focus() !== "composer")) {
      key.preventDefault();
      setLanded(null);
      return flash("Find marks cleared");
    }
    if (keybinds() === "emacs" && key.ctrl && key.name === "t") {
      key.preventDefault();
      p.onShowThoughts(!thoughts());
      flash(thoughts() ? "Reasoning visible (C-t folds)" : "Reasoning folded (C-t shows)");
      return;
    }
    if (keybinds() === "emacs" && key.ctrl && (key.name === "k" || key.name === "p")) {
      key.preventDefault();
      return setDialog("palette");
    }
    // The pickers directly, without the leader: C-r as a shell's history search, M-letter for the rest.
    if (keybinds() === "emacs" && key.ctrl && key.name === "r") {
      key.preventDefault();
      return setDialog("history");
    }
    // M-1 to M-9: that tab.
    if (keybinds() === "emacs" && key.meta && !key.ctrl && /^[1-9]$/.test(key.name)) {
      const index = Number(key.name) - 1;
      if (index < app.tabs().tabs.length) {
        key.preventDefault();
        void app.switchTab(index);
        return;
      }
    }
    if (keybinds() === "emacs" && key.meta && !key.ctrl) {
      const direct: Record<string, Dialog> = { h: "harness", m: "models", t: "thinking", r: "history" };
      const target = direct[key.name];
      if (target) {
        key.preventDefault();
        return setDialog(target);
      }
    }
    // Esc while editing a past prompt: the edit is dropped, the prompt stays as it was (before vim takes Esc for NORMAL).
    if (key.name === "escape" && app.editing() && !key.ctrl && !key.meta) {
      key.preventDefault();
      app.setEditing(null);
      composer?.clear();
      return flash("Edit cancelled");
    }
    if (key.name === "pageup" || key.name === "pagedown") {
      key.preventDefault();
      const step = Math.max(3, Math.floor(size().height / 2));
      glideBy(scroller, key.name === "pageup" ? -step : step);
      return;
    }
    if (key.ctrl && key.name === "c") {
      key.preventDefault();
      if (focus() === "composer" && composer && composer.plainText) return composer.clear();
      if (app.busy()) return app.stop();
      if (Date.now() - lastCtrlC < TWICE_MS) return p.onExit();
      lastCtrlC = Date.now();
      return flash("C-c again to quit (the chats keep running on the server)");
    }
    // A model writing a handoff's summary can be stopped: no chat is made, and the banner says so.
    if (key.name === "escape" && !key.ctrl && !key.meta && app.handoffWriting() && dialog() === null) {
      key.preventDefault();
      return void app.stopHandoff();
    }
    if (key.name === "escape" && focus() === "composer" && !pending() && app.busy()) {
      key.preventDefault();
      if (Date.now() - lastEsc < TWICE_MS) {
        lastEsc = 0;
        return app.stop();
      }
      lastEsc = Date.now();
      return flash("Esc again to stop the agent");
    }
  });

  const paletteItems = (): PaletteItem[] => {
    const items: PaletteItem[] = [];
    const c = app.chat();
    const boot = app.boot();
    const keys = actionKeys(keybinds());
    const name = (id: string) => boot?.harnesses.find((h) => h.id === id)?.displayName ?? id;
    const idle = c ? c.status === "idle" || c.status === "error" : true;
    const add = (item: Omit<PaletteItem, "section"> & { section?: string }) => items.push({ section: PALETTE_GROUPS[item.id] ?? (item.id.startsWith("width:") ? "View" : "More"), ...item });
    add({ id: "new", label: "New chat", hint: leader("n", keybinds()), run: () => runLeader("n") });
    add({ id: "new-tab", label: "New chat in a new tab", hint: leader("a", keybinds()), run: () => runLeader("a") });
    const open = app.tabs();
    if (open.tabs.length >= 2) {
      add({ id: "next-tab", label: "Next tab", hint: leader("]", keybinds()), run: () => runLeader("]") });
      add({ id: "prev-tab", label: "Previous tab", hint: leader("[", keybinds()), searchOnly: true, run: () => runLeader("[") });
    }
    if (open.tabs.length > 0) add({ id: "close-tab", label: "Close this tab", hint: leader("w", keybinds()), searchOnly: open.tabs.length < 2, run: () => runLeader("w") });
    open.tabs.forEach((tab, i) => {
      items.push({ id: `tab:${tab.key}`, section: "Tabs", label: tab.title || "New chat", hint: i < 9 ? `M-${i + 1}` : "", current: i === open.active, searchOnly: open.tabs.length < 2, run: () => void app.switchTab(i) });
    });
    if (c && app.busy()) add({ id: "stop", label: "Stop the agent", hint: "Esc Esc", run: app.stop });
    // The last prompt's actions (a click on any prompt offers the same for it).
    const prompts = c ? c.items.filter((i): i is UserItem => i.kind === "user" && !i.command) : [];
    const last = prompts[prompts.length - 1];
    if (c && last) {
      const through = prompts.length;
      const branch = idle && (c.capabilities.supportsRewind || through === 1 || c.capabilities.supportsFork);
      const why = idle ? "This harness cannot replace or branch from it" : "Wait until the agent is idle";
      add({ id: "retry", label: "Retry the last message", disabled: branch ? undefined : why, run: () => void app.rerun(through, last, last.text) });
      add({ id: "edit", label: "Edit the last message", disabled: branch ? undefined : why, run: () => app.setEditing({ through, item: last }) });
      if (c.checkpoints.includes(through)) add({ id: "undo", label: "Undo file changes from the last message…", disabled: idle ? undefined : "Wait until the agent is idle", run: () => app.setUndoTurn(through) });
      if (c.capabilities.supportsBranches && c.sessionId) add({ id: "branches", label: "Branches: continue a path an edit left behind…", keywords: "tree branch fork edit retry rewind history paths", run: () => setDialog("branches") });
      if (c.capabilities.supportsFork) add({ id: "fork", label: "Fork this chat into a new tab", searchOnly: true, disabled: idle ? undefined : "Wait until the agent is idle", run: () => void app.fork(through) });
    }
    if (c) {
      const changed = collectChanges(c.items, c.workspace.path).length;
      const noted = app.reviewComments(c.chatId).filter((thread) => thread.status === "open").length;
      add({
        id: "review",
        label: "Review changes",
        hint: noted > 0 ? `${noted} ${noted === 1 ? "comment" : "comments"}` : leader("d", keybinds()),
        disabled: changed > 0 ? undefined : "No files changed yet",
        run: () => setReviewing(true),
      });
    }
    add({ id: "board", label: "Agents board", hint: leader("k", keybinds()), keywords: "every session by column dashboard kanban needs working done", run: () => runLeader("k") });
    add({ id: "team", label: "Team: bots and their threads", hint: leader("T", keybinds()), keywords: "bots team threads researcher harness list", run: () => runLeader("T") });
    if (c) {
      const workers = c.delegated ?? [];
      const git = app.git();
      add({ id: "delegated", label: "Delegated work", hint: leader("j", keybinds()), keywords: "review a worker", disabled: workers.length > 0 ? undefined : "This chat has delegated nothing", run: () => runLeader("j") });
      add({ id: "active-work", label: "Active work", hint: leader("p", keybinds()), keywords: "workers jobs questions context", run: () => runLeader("p") });
      add({ id: "git", label: "Git", hint: leader("u", keybinds()), keywords: `stage commit diffs ${git?.branch ?? "detached"}`, run: () => setGitting(true) });
    }
    // The PR screen reads the project alone, so it is offered with no chat too.
    add({ id: "github", label: "GitHub", hint: "pull request, checks, stack", run: () => setHubbing(true) });
    if (c && runnables().length > 0) add({ id: "run", label: "Run a command from the answer…", hint: leader("x", keybinds()), run: () => setDialog("run") });
    add({ id: "quote", label: "Quote the selection into the message", hint: "M-q", searchOnly: true, run: quoteSelection });
    if (app.putBackable()) add({ id: "put-back", label: "Put the undone files back", hint: leader("z", keybinds()), run: () => void app.putBack() });
    if (c && last) {
      const turns = buildTurns(c.items, c.status, c.runStartedAt);
      const done = [...turns].reverse().find((x) => x.prompt && x.answer?.text);
      if (done?.answer?.text) {
        const answer = done.answer.text;
        add({ id: "copy-answer", label: "Copy the last answer", searchOnly: true, run: () => { void renderer.copyToClipboardOSC52(answer); flash("Copied the last answer"); } });
        add({ id: "copy-turn", label: "Copy the last turn as Markdown", searchOnly: true, run: () => { void renderer.copyToClipboardOSC52(turnMarkdown(done, c.workspace.path)); flash("Copied the last turn as Markdown"); } });
      }
    }
    if (c && last) {
      const lastDone = [...buildTurns(c.items, c.status, c.runStartedAt)].reverse().find((x) => x.prompt && x.answer);
      if (lastDone?.prompt) add({ id: "timing", label: "Timing of the last turn", keywords: "waterfall slow speed duration steps calls", run: () => { app.setTimingFor(lastDone.prompt?.id ?? null); setDialog("timing"); } });
    }
    add({ id: "usage", label: "Usage across chats", keywords: "tokens cost spend cache models harnesses", run: () => setDialog("usage") });
    if (c) add({ id: "find", label: "Find in chat…", hint: "C-s", keywords: "search text turns", run: () => setDialog("find") });
    if (c && landed()) add({ id: "find-clear", label: "Clear find marks", hint: "M-n / M-p stop stepping", keywords: "find search unmark gutter", run: () => { setLanded(null); flash("Find marks cleared"); } });
    if (c?.capabilities.supportsRename) add({ id: "rename", label: "Rename this chat…", keywords: "title name call retitle", run: () => { setDialog(null); if (!composer) return; composer.setText("/rename "); composer.gotoBufferEnd(); leave(); } });
    add({ id: "edit-draft", label: "Edit the draft in $EDITOR", hint: "M-e", keywords: "external editor vim nano long prompt compose", run: () => void editDraft() });
    {
      // Tern's "Show failed calls": the latest call that failed, its work folds opened and its turn in view.
      const failed = [...(c?.items ?? [])].reverse().find((item) => item.kind === "tool" && item.status === "error");
      if (failed) add({ id: "failed-call", label: "Show the last failed call", keywords: "error red broke test failure", run: () => revealTool(failed.id) });
    }
    if ((app.chat()?.checkpoints.length ?? 0) > 0) add({ id: "timeline", label: "File timeline…", keywords: "checkpoints undo restore files before each prompt history changes", run: () => setDialog("timeline") });
    if (app.workspace()) add({ id: "compare", label: "Compare agents on the draft in worktrees…", hint: "one prompt, each agent its own checkout", keywords: "race fan out several harnesses isolated", run: () => openCompare() });
    if (app.workspace()) add({ id: "worktrees", label: "Worktrees…", hint: "make one, or open a chat in one", keywords: "git isolated checkout branch tree new worktree", run: () => setDialog("worktrees") });
    if (c || app.workspace()) add({ id: "open-file", label: "Open a file…", keywords: "view read mention attach project files path", run: () => setDialog("files") });
    add({ id: "search-chats", label: "Search every chat…", keywords: "find text sessions history all projects harnesses grep", run: () => setDialog("chats") });
    add({ id: "history", label: "History…", hint: keys.history, keywords: "every session by project", run: () => setDialog("history") });
    add({ id: "sessions", label: "Browse sessions", hint: leader("s", keybinds()), run: () => runLeader("s") });
    add({ id: "sidebar", label: sidebar() ? "Fold the side panel" : "Unfold the side panel", hint: leader("b", keybinds()), run: () => runLeader("b") });
    add({ id: "panel", label: sidebar() && sideTab() === "info" ? "Show sessions" : "Show info: context, usage, git, limits", hint: leader("i", keybinds()), run: () => runLeader("i") });
    add({ id: "work", label: showWork() ? "Fold the work" : "Show the work of every turn", hint: leader("e", keybinds()), run: () => runLeader("e") });
    add({ id: "thoughts", label: thoughts() ? "Fold all reasoning" : "Show all reasoning", hint: keys.thoughts, run: () => { p.onShowThoughts(!thoughts()); setDialog(null); } });
    add({ id: "keybinds", label: keybinds() === "vim" ? "Emacs keybinds: the C-x chords" : "Vim keybinds: NORMAL keys, Space actions", keywords: "emacs vim keys mode style", hint: leader("v", keybinds()), run: () => runLeader("v") });
    add({ id: "glass", label: app.glass() ? "Glass off: solid panels" : "Glass on: see the terminal through", hint: leader("g", keybinds()), run: () => runLeader("g") });
    // Plain Unicode marks work in every font; Nerd Font glyphs (omp's look) need a patched one, so it is a choice and the default stays Unicode.
    add({
      id: "icons",
      label: iconSet() === "nerd" ? "Icons: plain Unicode (any font)" : "Icons: Nerd Font glyphs (needs a Nerd Font)",
      keywords: "glyphs symbols nerd font unicode pencil",
      run: () => {
        const next: IconSet = iconSet() === "nerd" ? "unicode" : "nerd";
        setIconSet(next);
        p.onIcons?.(next);
        setDialog(null);
        flash(next === "nerd" ? "Nerd Font icons on (back with the palette: Icons)" : "Plain Unicode icons");
      },
    });
    add({ id: "presets", label: "Presets: start a chat with a saved agent setup…", keywords: "preset role agent profile bundle model thinking harness save", run: () => setDialog("presets") });
    // The shared chat width (config.yml's chat_width), as the web UI's Settings dialog sets it: every device draws it (C-x l cycles).
    CHAT_WIDTHS.forEach((w) => add({ id: `width:${w}`, label: `Chat width: ${chatWidthLabel(w)}`, keywords: "column layout measure", current: (boot?.ui.chatWidth ?? null) === w, run: () => void pickWidth(w) }));
    if (c?.capabilities.supportsCompact) add({ id: "compact", label: "Compact context", hint: leader("c", keybinds()), disabled: idle ? undefined : "Wait until the agent is idle", run: () => runLeader("c") });
    const caps = c?.capabilities ?? app.harness()?.capabilities;
    add({ id: "model", label: "Choose model…", hint: keys.model, disabled: caps?.supportsModelSelection ? undefined : "This harness has no models to pick", run: () => setDialog("models") });
    if (caps?.supportsThinkingLevel) add({ id: "thinking", label: "Choose thinking level…", hint: keys.thinking, run: () => setDialog("thinking") });
    if (c?.capabilities.supportsPermissionMode && c.config.permissionModes?.length) add({ id: "permission", label: "Choose permission mode…", keywords: "approvals ask auto accept edits", run: () => setDialog("permission") });
    if (c) add({ id: "queue", label: "Edit queued messages…", keywords: "steering follow-up pending waiting", run: () => setDialog("queue") });
    add({ id: "refresh-models", label: "Refresh models", keywords: "reload default list", ...(idle ? {} : { disabled: "Wait until the agent is idle" }), run: () => void app.refreshModels() });
    add({ id: "harness", label: hasPrompt() ? "Choose harness, or hand this chat off…" : "Choose harness…", hint: keys.harness, run: () => setDialog("harness") });
    add({ id: "quit", label: "Quit atui", hint: leader("q", keybinds()), searchOnly: true, run: p.onExit });
    const sessions = app.overview().sessions;
    sessions.forEach((s, i) => {
      items.push({
        id: `s:${s.id}`,
        section: "Sessions",
        label: s.title || "New chat",
        hint: app.overview().workspaces.find((w) => w.id === s.workspaceId)?.name ?? "",
        keywords: name(s.harnessId),
        searchOnly: i >= 8,
        current: c !== null && (c.sessionId === s.id || s.liveChatId === c.chatId),
        run: () => void app.openSession(s),
      });
    });
    if (c?.capabilities.supportsThinkingLevel) {
      for (const level of c.config.thinkingLevels) {
        items.push({ id: `t:${level}`, section: "Thinking", label: `Thinking: ${level}`, searchOnly: true, current: level === c.config.thinkingLevel, disabled: idle ? undefined : "Wait until the agent is idle", run: () => void app.configure({ thinkingLevel: level }) });
      }
    }
    // Stable by heading, so each group is one run and the heading prints once.
    const place = (section: string) => { const at = PALETTE_ORDER.indexOf(section); return at < 0 ? PALETTE_ORDER.length : at; };
    return items.map((item, at) => ({ item, at })).sort((a, b) => place(a.item.section) - place(b.item.section) || a.at - b.at).map((x) => x.item);
  };

  /** The models to offer: the chat's own list, else the start screen's catalog (which the first message's chat starts on). */
  const modelItems = (): PaletteItem[] => {
    const c = app.chat();
    const idle = !c || c.status === "idle" || c.status === "error";
    const current = app.chips().model?.key ?? null;
    return app.pickerModels().map((m) => ({
      id: m.key,
      section: m.provider,
      label: m.name,
      hint: m.provider,
      keywords: m.key,
      current: m.key === current,
      disabled: idle ? undefined : "Wait until the agent is idle",
      run: () => void app.pickModel(m.key),
    }));
  };

  /** With a conversation open, first the harnesses it can move to (the web UI's handoff), then the one for new chats. */
  const harnessItems = (): PaletteItem[] => {
    const harnesses = app.boot()?.harnesses ?? [];
    const c = app.chat();
    const moves: PaletteItem[] =
      c && hasPrompt()
        ? harnesses
            .filter((h) => h.id !== c.harnessId)
            .map((h) => ({
              id: `move:${h.id}`,
              section: "Hand off this chat to",
              label: h.displayName,
              // The picker's hint column is short: the turns copied, or a summary sent. Picking one asks how (and which model).
              hint: HANDOFF_SHORT_HINTS[howFor(h)],
              disabled: h.available ? undefined : (h.reason ?? "Not available"),
              run: () => { setHandoffTo(h); setHandoffModel(null); setWriterPick(null); setDialog("handoff"); },
            }))
        : [];
    const fresh = harnesses.map((h) => ({
      id: h.id,
      section: "Harness for new chats",
      label: h.displayName,
      hint: h.version ?? "",
      current: h.id === app.harnessId(),
      disabled: h.available ? undefined : (h.reason ?? "Not available"),
      run: () => app.chooseHarness(h.id),
    }));
    return [...moves, ...fresh];
  };

  /** The harness whose handoff is being asked about, and the model picked for it (null: the target's default). */
  const [handoffTo, setHandoffTo] = createSignal<HarnessStatus | null>(null);
  const [handoffModel, setHandoffModel] = createSignal<string | null>(null);
  /** The writer the user chose for a model-written summary (null: the default, as the server would pick it). */
  const [writerPick, setWriterPick] = createSignal<{ harness: string; model: string | null } | null>(null);
  const inHandoff = () => dialog() === "handoff" || dialog() === "handoff-model" || dialog() === "handoff-writer" || dialog() === "handoff-writer-model";
  /** The target's models and default for this project, read when its handoff picker opens. */
  const [handoffModels] = createResource(
    () => (inHandoff() && handoffTo()?.capabilities.supportsModelSelection ? handoffTo()?.id : undefined),
    (id) => app.handoffCatalog(id),
  );
  const handoffModelName = () => {
    const key = handoffModel() ?? handoffModels()?.defaultModel?.model ?? null;
    return key ? (handoffModels()?.models.find((m) => m.key === key)?.name ?? key) : "default";
  };
  /** Whether a model can write the summary here, and who by default: the chat's own harness and model, or the target once it is limited. */
  const writerPlan = () => {
    const c = app.chat();
    const target = handoffTo();
    const harnesses = app.boot()?.harnesses ?? [];
    if (!c || !target) return null;
    return planWriter({
      source: handoffSource(c, harnesses),
      limits: app.limits(),
      target: { id: target.id, displayName: target.displayName, model: handoffModel(), limited: limitedHarnessNames(app.limits()).has(target.displayName) },
      harnesses,
      includeWebOnly: false,
    });
  };
  /** The writer in force: the user's pick, else the default (null when no one can write). */
  const effectiveWriter = (): { harness: string; model: string | null } | null => {
    const plan = writerPlan();
    return writerPick() ?? (plan?.ok ? plan.writer : null);
  };
  const writerHarness = () => app.boot()?.harnesses.find((h) => h.id === effectiveWriter()?.harness);
  /** The effective writer's models, for naming its model on the row and for the writer's model picker. */
  const [writerModels] = createResource(
    () => (inHandoff() && writerHarness()?.capabilities.supportsModelSelection ? writerHarness()?.id : undefined),
    (id) => app.handoffCatalog(id),
  );
  const writerModelName = (): string | null => {
    const key = effectiveWriter()?.model ?? null;
    return key ? (writerModels()?.models.find((m) => m.key === key)?.name ?? key) : null;
  };
  /** The second picker, "Hand off to <name>": how it continues (the summary built from code, or one a model writes), then the model it starts on; Enter on a how-row hands off. */
  const handoffItems = (): PaletteItem[] => {
    const target = handoffTo();
    if (!target) return [];
    const model = handoffModel() ? { model: handoffModel() as string } : {};
    const go = (how: HandoffHow) => () => void app.handoff(target.id, { how, ...model });
    const rows: PaletteItem[] = (["copy", "summary"] as const).map((how) => ({
      id: how,
      section: "How it continues",
      label: HANDOFF_LABELS[how],
      hint: how === "copy" && !canCopy(target) ? cannotCopyReason(target.displayName) : HANDOFF_SHORT_HINTS[how],
      current: howFor(target) === how,
      disabled: how === "copy" && !canCopy(target) ? cannotCopyReason(target.displayName) : undefined,
      run: go(how),
    }));
    const plan = writerPlan();
    const writer = effectiveWriter();
    if (plan && !plan.ok) rows.push({ id: "written", section: "How it continues", label: HANDOFF_WRITTEN_ROW, hint: plan.reason, disabled: plan.reason, run: () => undefined });
    else if (plan?.ok && writer) {
      const pick = writerPick();
      const asked = pick ? { harness: pick.harness, ...(pick.model ? { model: pick.model } : {}) } : {};
      rows.push({
        id: "written",
        section: "How it continues",
        label: handoffWrittenRow(writerHarness()?.displayName ?? writer.harness, writerModelName()),
        // The row's own words are long; the hint says only what the label cannot (the chat is limited).
        hint: !pick && plan.note ? "chat limited" : "",
        run: () => void app.handoff(target.id, { how: "summary", ...model, writer: asked }),
      });
      rows.push({ id: "written-choose", section: "How it continues", label: HANDOFF_WRITTEN_CHOOSE, hint: "pick the writer", run: () => setDialog("handoff-writer") });
    }
    if (target.capabilities.supportsModelSelection) rows.push({ id: "model", section: "Model", label: `Model: ${handoffModelName()} ▸`, hint: "pick one", run: () => setDialog("handoff-model") });
    return rows;
  };
  const handoffModelItems = (): PaletteItem[] =>
    (handoffModels()?.models ?? []).map((m) => ({
      id: m.key,
      section: m.provider,
      label: m.name,
      hint: m.provider,
      keywords: m.key,
      current: m.key === (handoffModel() ?? handoffModels()?.defaultModel?.model),
      run: () => { setHandoffModel(m.key); setDialog("handoff"); },
    }));
  /** The harnesses that may write a summary here: available, read-only capable, and not web-only. */
  const writerItems = (): PaletteItem[] =>
    writerHarnesses(app.boot()?.harnesses ?? [], { includeWebOnly: false }).map((h) => ({
      id: h.id,
      section: "Writer",
      label: h.displayName,
      hint: h.id === app.chat()?.harnessId ? "this chat's harness" : (h.version ?? ""),
      current: h.id === effectiveWriter()?.harness,
      run: () => {
        setWriterPick({ harness: h.id, model: null });
        setDialog(h.capabilities.supportsModelSelection ? "handoff-writer-model" : "handoff");
      },
    }));
  const writerModelItems = (): PaletteItem[] => {
    const writer = effectiveWriter();
    return (writerModels()?.models ?? []).map((m) => ({
      id: m.key,
      section: m.provider,
      label: m.name,
      hint: m.provider,
      keywords: m.key,
      current: m.key === (writer?.model ?? writerModels()?.defaultModel?.model),
      run: () => { if (writer) setWriterPick({ harness: writer.harness, model: m.key }); setDialog("handoff"); },
    }));
  };

  const thinkingItems = (): PaletteItem[] => {
    const c = app.chat();
    const caps = c?.capabilities ?? app.harness()?.capabilities;
    if (!caps?.supportsThinkingLevel) return [];
    const idle = !c || c.status === "idle" || c.status === "error";
    const current = app.chips().level;
    return app.pickerLevels().map((level) => ({
      id: level,
      section: "Thinking",
      label: level,
      current: level === current,
      disabled: idle ? undefined : "Wait until the agent is idle",
      run: () => void app.pickThinking(level),
    }));
  };

  /** Bring one turn into view; its work opens first when the match is in it (a fold hides it). */
  const revealTurn = (index: number, inWork: boolean) => {
    if (inWork) setShowWork(true);
    // A fold that opens moves everything below it: measure after the next frame.
    setTimeout(() => {
      const box = scroller;
      if (!box) return;
      const y = box.content.getChildren().map((child) => (child as { y: number }).y)[index];
      if (y !== undefined) {
        mark();
        glideTo(box, y);
      }
    }, inWork ? 80 : 0);
  };

  /** A snippet without the project's own path: the whole of it where it appears, and the tail of it where the snippet's cut began in the middle of it ("…RXL/ws/alpha/src/a.ts"). */
  const plainPath = (snippet: string, root: string): string => {
    let out = snippet.split(root).join("");
    // A cut that ends on the project's folder, just before the file's own name: the folder says nothing, so it goes and the cut shows.
    const bare = root.replace(/\/$/, "");
    if (out.endsWith(bare + "…")) out = out.slice(0, -bare.length - 1) + "…";
    else if (out.includes(bare + "…")) out = out.replace(bare + "…", "…");
    for (let i = 1; i < root.length - 3; i++) {
      const tail = root.slice(i);
      const at = out.indexOf(tail);
      if (at >= 0 && at <= 1) {
        out = out.slice(at + tail.length);
        break;
      }
    }
    return out;
  };

  /** Find in chat: the turns that mention what is typed, each with a line around the first match; Enter goes to the turn. */
  const findItems = (query: string): PaletteItem[] => {
    const c = app.chat();
    if (!c) return [];
    const turns = buildTurns(c.items, c.status, c.runStartedAt);
    // A row is one line: a short radius keeps the match inside what the picker draws, and the project's own path is dropped as the transcript drops it.
    const root = `${c.workspace.path}/`;
    const hits = findTurns(turns, query, 30, c.workspace.path);
    return hits.map((m) => ({
      id: `find:${m.turnId}`,
      section: "Turns",
      // The match is what a find row is for, so it takes the whole label; the hint names the turn.
      label: plainPath(m.snippet, root),
      hint: `turn ${m.index + 1}${m.inWork ? " · work" : ""}${m.count > 1 ? ` · ${m.count}×` : ""}`,
      run: () => { setLanded({ query, turnId: m.turnId, of: hits.length > 1 ? `${hits.indexOf(m) + 1}/${hits.length}` : undefined }); revealTurn(m.index, m.inWork); if (hits.length > 1) flash(`match ${hits.indexOf(m) + 1} of ${hits.length} · M-n next · M-p previous`, 8000); },
    }));
  };

  /** The find that last landed (its words and the turn it landed on): M-n and M-p step to the next and previous turn that matches, as a browser's find does, without reopening the sheet. */
  const [landed, setLanded] = createSignal<{ query: string; turnId: string; /** Which match of the chat's turns this is, "2/5", when there are several. */ of?: string } | null>(null);
  // A find belongs to the chat it was made in: another chat starts without its marks, and M-n / M-p do nothing there until a new find lands.
  createEffect(on(() => app.chat()?.chatId, () => setLanded(null), { defer: true }));
  // A call's file link (a click on its "View" line) opens the file sheet on that file.
  createEffect(on(() => app.filePeek(), (file) => { if (file) setDialog("files"); }, { defer: true }));
  const stepFind = (by: 1 | -1) => {
    const found = landed();
    const c = app.chat();
    if (!found || !c) return false;
    const hits = findTurns(buildTurns(c.items, c.status, c.runStartedAt), found.query, 30, c.workspace.path);
    if (hits.length === 0) { setLanded(null); return false; }
    const at = hits.findIndex((m) => m.turnId === found.turnId);
    const next = hits[at < 0 ? (by === 1 ? 0 : hits.length - 1) : (at + by + hits.length) % hits.length] as (typeof hits)[number];
    setLanded({ query: found.query, turnId: next.turnId, of: hits.length > 1 ? `${hits.indexOf(next) + 1}/${hits.length}` : undefined });
    revealTurn(next.index, next.inWork);
    flash(`match ${hits.indexOf(next) + 1} of ${hits.length} · M-n next · M-p previous`, 8000);
    return true;
  };

  /** Search every chat: the server's bounded read of every session (the web's Search chats), one row per chat with its first hit. Results arrive after a short pause; a row opens its chat with the words landed in the first turn that has them. */
  const [chatHits, setChatHits] = createSignal<{ q: string; items: PaletteItem[] }>({ q: "", items: [] });
  // A body hit whose snippet is the chat's own title says nothing the row has not said: its hint falls back to the harness.
  const sameWords = (snippet: string | undefined, title: string | undefined) => {
    const a = (snippet ?? "").trim().toLowerCase();
    const b = (title ?? "").trim().toLowerCase();
    return a.length > 0 && b.length > 0 && (a.includes(b) || b.includes(a));
  };
  /** Worktrees (the web's picker, without its setup step): this project's isolated checkouts, each opening a new chat in it, and the typed name offered as a new one from HEAD. */
  const [trees] = createResource(
    () => (dialog() === "worktrees" ? app.workspace()?.id : undefined),
    (id) => app.server.call<{ worktrees: WorktreeInfo[] }>(`/api/workspaces/${encodeURIComponent(id)}/worktrees`).then((r) => r.worktrees).catch(() => [] as WorktreeInfo[]),
  );
  /** Compare (the web's CompareDialog): the composer's draft goes to two to four agents at once, each in a new worktree of its own and with its own chat; nothing merges. The draft is the prompt, so the sheet only asks who. */
  const [compareChoice, setCompareChoice] = createSignal<Array<ReturnType<typeof compareHarnesses>[number]["id"]>>([]);
  const compareHarnesses = () => (app.boot()?.harnesses ?? []).filter((h) => h.available && !h.capabilities.webOnly);
  const openCompare = () => {
    if (!composer?.plainText.trim()) return flash("Write the prompt first: every agent gets it");
    if (compareHarnesses().length < 2) return flash("Compare needs two available agents");
    const mine = app.harness()?.id;
    const ids = compareHarnesses().map((h) => h.id);
    setCompareChoice((mine && ids.includes(mine) ? [mine, ...ids.filter((id) => id !== mine)] : ids).slice(0, 2));
    setDialog("compare");
  };
  const comparePrefix = (prompt: string) => {
    const words = prompt.toLowerCase().replace(/[^a-z0-9]+/g, " ").trim().split(" ").filter(Boolean).slice(0, 3).join("-");
    return `${words || "compare"}-${Date.now().toString(36).slice(-6)}`.slice(0, 40);
  };
  const compareItems = (): PaletteItem[] => {
    const chosen = compareChoice();
    const ready = chosen.length >= 2 && chosen.length <= 4;
    return [
      {
        id: "cmp:start",
        section: "Compare",
        label: `Start with ${chosen.length} agent${chosen.length === 1 ? "" : "s"}`,
        hint: "Enter",
        disabled: ready ? undefined : "Pick two to four agents",
        run: () => {
          const ws = app.workspace();
          const prompt = composer?.plainText ?? "";
          if (!ws || !prompt.trim()) return;
          setDialog(null);
          flash("Starting the comparison…");
          void app.server
            // The task prefix names each worktree, and a worktree's name is taken for good: the draft's first words plus a time suffix keep a second comparison from colliding with the first.
            .call<{ raceId: string | null; results: Array<{ harnessId: string; error?: string }> }>("/api/compare", { body: { workspaceId: ws.id, name: comparePrefix(prompt), base: "HEAD", prompt, choices: chosen.map((harnessId) => ({ harnessId })) } })
            .then((r) => {
              const failed = r.results.filter((x) => x.error);
              composer?.setText("");
              app.setBanner({ level: failed.length > 0 ? "warning" : "info", text: failed.length > 0 ? `Started ${r.results.length - failed.length} of ${r.results.length}: ${failed.map((x) => `${x.harnessId}: ${x.error}`).join("; ")}` : `Started ${r.results.length} agents, each in its own worktree` });
              if (r.raceId && failed.length < r.results.length) openRace(r.raceId);
            })
            .catch((error: unknown) => app.setBanner({ level: "warning", text: error instanceof Error ? error.message : String(error) }));
        },
      },
      ...compareHarnesses().map((h): PaletteItem => ({
        id: `cmp:${h.id}`,
        section: "Run it with",
        label: `${chosen.includes(h.id) ? "◉" : "○"} ${h.displayName}`,
        hint: chosen.includes(h.id) ? "Enter to leave out" : "Enter to include",
        run: () => setCompareChoice((now) => (now.includes(h.id) ? now.filter((id) => id !== h.id) : now.length >= 4 ? now : [...now, h.id])),
      })),
    ];
  };
  /** A comparison's sheet (the web's Race panel): each member's state and changes, its chat to open (Review there reads its diff), and the winner to keep or apply. Refreshed every two seconds while it is open. */
  const [raceId, setRaceId] = createSignal<string | null>(null);
  const [raceRead, { refetch: refetchRace }] = createResource(
    () => (dialog() === "race" ? raceId() : null),
    (id) => app.server.call<RaceSummary>(`/api/races/${encodeURIComponent(id)}`).catch(() => null),
  );
  /** The comparison being shown: a resource keeps the last value while the next one loads, so a second comparison must not wear the first one's rows. */
  const race = () => {
    const r = raceRead();
    return r && r.id === raceId() ? r : undefined;
  };
  createEffect(() => {
    if (dialog() !== "race") return;
    const timer = setInterval(() => void refetchRace(), 2000);
    onCleanup(() => clearInterval(timer));
  });
  const openRace = (id: string) => {
    setRaceId(id);
    setDialog("race");
  };
  const raceAct = (path: string, bodyValue: unknown, done: (r: never) => string) =>
    void app.server
      .call(`/api/races/${encodeURIComponent(raceId() ?? "")}/${path}`, { body: bodyValue })
      .then((r) => {
        app.setBanner({ level: "info", text: done(r as never) });
        void refetchRace();
      })
      .catch((error: unknown) => app.setBanner({ level: "warning", text: error instanceof Error ? error.message : String(error) }));
  /** Losers whose unmerged branch the cleanup may drop (the web's "Discard its branch" boxes), and what the last cleanup did, in the panel's words. */
  const [raceDiscard, setRaceDiscard] = createSignal<string[]>([]);
  const [raceCleaned, setRaceCleaned] = createSignal<RaceCleanupResult["results"] | null>(null);
  const raceName = (harnessId: string) => app.boot()?.harnesses.find((h) => h.id === harnessId)?.displayName ?? harnessId;
  const raceItems = (query: string): PickerItem[] => {
    const r = race();
    if (!r) return [];
    const items: PickerItem[] = r.members.map((m) => ({
      id: `race:${m.chatId}`,
      section: "Agents",
      label: `${r.winnerChatId === m.chatId ? "★ " : ""}${raceName(m.harnessId)}${m.model ? ` · ${m.model}` : ""}`,
      hint: `${STATUS_WORD[m.status]}${m.added !== undefined ? ` · +${m.added} −${m.removed ?? 0}${m.files ? ` · ${m.files.length} file${m.files.length === 1 ? "" : "s"}` : ""}` : ""}${m.dirty ? " · uncommitted" : ""}`,
      run: () => {
        setDialog(null);
        void app.openChat(m.chatId);
      },
    }));
    // A winner is never final: while the comparison stands, every other agent can still be picked (the web keeps "Pick X" on each).
    for (const m of r.members) {
      if (r.winnerChatId === m.chatId) continue;
      const name = raceName(m.harnessId);
      items.push({ id: `keep:${m.chatId}`, section: "Pick a winner", label: r.winnerChatId === null ? `Keep ${name}'s as the winner` : `Make ${name} the winner instead`, hint: "stays in its worktree", run: () => raceAct("winner", { chatId: m.chatId, mode: "keep" }, () => { setRaceCleaned(null); return `${name} marked as the winner`; }), stay: true });
      items.push({ id: `apply:${m.chatId}`, section: "Pick a winner", label: `Apply ${name}'s changes here`, hint: "into this tree, uncommitted", run: () => raceAct("winner", { chatId: m.chatId, mode: "apply" }, (x: RaceWinnerResult) => { setRaceCleaned(null); return x.instructions; }), stay: true });
    }
    if (r.winnerChatId !== null) {
      const losers = r.members.filter((m) => m.chatId !== r.winnerChatId);
      for (const m of losers) {
        if ((m.unmerged ?? 0) <= 0) continue;
        const on = raceDiscard().includes(m.chatId);
        items.push({ id: `discard:${m.chatId}`, section: "Tidy up", label: `${on ? "◉" : "○"} Discard ${raceName(m.harnessId)}'s branch too`, hint: `${loserState(m)}; Enter ${on ? "keeps" : "drops"} it`, run: () => setRaceDiscard((now) => (on ? now.filter((id) => id !== m.chatId) : [...now, m.chatId])), stay: true });
      }
      if (losers.length > 0) {
        items.push({
          id: "race:cleanup",
          section: "Tidy up",
          label: `Clean up ${losers.length} loser${losers.length === 1 ? "" : "s"}`,
          hint: "skips running or uncommitted ones",
          stay: true,
          run: () =>
            raceAct("cleanup", { discard: raceDiscard() }, (x: RaceCleanupResult) => {
              setRaceCleaned(x.results);
              setRaceDiscard([]);
              const kept = x.results.filter((row) => row.reason && row.reason !== "branch_kept").length;
              return kept === 0 ? "Cleaned up every loser" : `Cleaned up ${x.results.length - kept} of ${x.results.length}; the rest were kept (see the list)`;
            }),
        });
      }
      for (const row of raceCleaned() ?? []) {
        const m = r.members.find((x) => x.chatId === row.chatId);
        items.push({ id: `did:${row.chatId}`, section: "Last cleanup", label: m ? raceName(m.harnessId) : row.chatId, hint: row.reason ? CLEANUP_WORD[row.reason] ?? row.reason : "worktree and branch removed", inert: true, run: () => {} });
      }
    }
    const q = query.trim().toLowerCase();
    return q ? items.filter((i) => `${i.label} ${i.hint ?? ""}`.toLowerCase().includes(q)) : items;
  };
  /** What an agent's row shows beside the list: its opening answer, then what it changed against the fork point, file by file, and the first file's diff. */
  const racePreview = (item: PaletteItem): Promise<PreviewText | null> | null => {
    const r = race();
    const chatId = item.id.startsWith("race:") && item.id !== "race:cleanup" ? item.id.slice(5) : null;
    const m = r && chatId ? r.members.find((x) => x.chatId === chatId) : undefined;
    if (!r || !m) return null;
    const files = m.files ?? [];
    const head = `${raceName(m.harnessId)}${m.model ? ` · ${m.model}` : ""} · ${STATUS_WORD[m.status]}`;
    const top = [m.answer ? clip(m.answer, 300) : "No answer yet", "", files.length === 0 ? "Nothing changed against the fork point." : files.map((f) => `${f.binary ? "binary" : `+${f.added} −${f.removed}`}  ${f.path}`).join("\n")].join("\n");
    const first = files.find((f) => !f.binary);
    if (!first) return Promise.resolve({ head, body: top });
    return app.server
      .call<RaceFileDiff>(`/api/races/${encodeURIComponent(r.id)}/members/${encodeURIComponent(m.chatId)}/diff?path=${encodeURIComponent(first.path)}`)
      .then((d) => ({ head, body: `${top}\n\n${first.path}\n${(d.diff?.lines ?? []).slice(0, 40).map((l) => `${l.kind === "add" ? "+" : l.kind === "del" ? "−" : " "} ${l.text}`).join("\n")}` }))
      .catch(() => ({ head, body: top }));
  };
  /** The presets sheet: each saved bundle starts a chat (x forgets it), and the last row saves what this screen has now. */
  const presetItems = (): PaletteItem[] => {
    const harnessName = (id: string) => app.boot()?.harnesses.find((h) => h.id === id)?.displayName ?? id;
    const rows: PaletteItem[] = app.presets().map((preset) => ({
      id: `preset:${preset.name}`,
      section: "Start a chat with",
      label: preset.name,
      // The catalog on this screen is the current harness's: a preset for another harness shows its model's own key.
      hint: presetWords(preset, harnessName(preset.harnessId), preset.harnessId === (app.chat()?.harnessId ?? app.harnessId()) ? app.pickerModels().find((m) => m.key === preset.model)?.name : undefined, preset.harnessId === app.chat()?.harnessId ? app.chat()?.config.permissionModes?.find((m) => m.id === preset.permissionMode)?.label : undefined),
      disabled: app.boot()?.harnesses.find((h) => h.id === preset.harnessId)?.available === false ? "That harness is not available" : undefined,
      run: () => {
        setDialog(null);
        app.startPreset(preset);
        flash(`New chat from “${preset.name}”`);
      },
    }));
    rows.push({ id: "preset:save", section: "This setup", label: "Save this setup as a preset…", hint: "harness · model · level · mode", run: () => setDialog("preset-save") });
    return rows;
  };
  /** The save sheet: what is typed is the name; one row says what it will keep, and whether it replaces one. */
  const presetSaveItems = (query: string): PaletteItem[] => {
    const name = presetName(query);
    if (!name) return [];
    const same = app.presets().some((x) => x.name.toLowerCase() === name.toLowerCase());
    const chips = app.chips();
    return [
      {
        id: "preset:name",
        section: same ? "Replace" : "Save",
        label: `${same ? "Replace" : "Save as"} “${name}”`,
        hint: [app.harness()?.displayName, chips.label, app.chat()?.config.permissionModes?.find((m) => m.id === app.chat()?.config.permissionMode)?.label].filter(Boolean).join(" · "),
        run: () => {
          setDialog(null);
          const saved = app.savePreset(name);
          if (saved) flash(`Preset “${saved.name}” saved`);
        },
      },
    ];
  };
  const openTreeChat = async (workspace: WorkspaceInfo) => {
    setDialog(null);
    app.newChat({ newTab: true, workspace });
  };
  const worktreeItems = (query: string): PaletteItem[] => {
    const q = query.trim();
    const ws = app.workspace();
    const items: PaletteItem[] = [];
    if (q && ws) {
      items.push({
        id: "wt:new",
        section: "New",
        label: `Create worktree “${q}” from HEAD`,
        hint: "Enter",
        run: () => {
          setDialog(null);
          void app.server
            .call<WorktreeInfo & { workspace: WorkspaceInfo }>(`/api/workspaces/${encodeURIComponent(ws.id)}/worktrees`, { body: { name: q, base: "HEAD" } })
            .then((made) => {
              void openTreeChat(made.workspace);
            })
            .catch((error: unknown) => app.setBanner({ level: "warning", text: error instanceof Error ? error.message : String(error) }));
        },
      });
    }
    for (const tree of trees() ?? []) {
      if (q && !`${tree.branch} ${tree.id}`.toLowerCase().includes(q.toLowerCase())) continue;
      items.push({
        id: `wt:${tree.id}`,
        section: "Worktrees",
        label: tree.branch,
        hint: `from ${tree.base} · ${ago(new Date(tree.createdAt).toISOString())}`,
        run: () => {
          void app.server.call<WorkspaceInfo>("/api/workspaces/open", { body: { path: tree.path } }).then(openTreeChat).catch((error: unknown) => app.setBanner({ level: "warning", text: error instanceof Error ? error.message : String(error) }));
        },
      });
    }
    return items;
  };
  /** Open a file: the project's own files by name (the server's ranked list), the file's head beside the row (the web's file viewer, read-only), and Enter puts an @mention of it in the message. */
  const [fileHits, setFileHits] = createSignal<{ q: string; items: PaletteItem[] }>({ q: "\u0000", items: [] });
  let fileSeq = 0;
  let fileTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(fileTimer));
  const fileItems = (query: string): PaletteItem[] => {
    const q = query.trim();
    const have = fileHits();
    if (have.q !== q) {
      const mine = ++fileSeq;
      clearTimeout(fileTimer);
      fileTimer = setTimeout(() => {
        void app.searchFiles(q).then((files) => {
          if (mine !== fileSeq) return;
          setFileHits({
            q,
            items: files.slice(0, 60).map((file) => ({
              id: `file:${file}`,
              section: "Files",
              label: file,
              run: () => {
                setDialog(null);
                if (!composer) return;
                const now = composer.plainText.trimEnd();
                composer.setText(`${now ? `${now} ` : ""}@${file} `);
                composer.gotoBufferEnd();
                leave();
              },
            })),
          });
        });
      }, 120);
    }
    return have.items;
  };
  const FILE_PREVIEW_LINES = 60;
  const filePreview = (item: PaletteItem): Promise<PreviewText | null> | null => {
    const file = item.id.startsWith("file:") ? item.id.slice(5) : null;
    const ws = app.chat()?.workspace ?? app.workspace();
    if (!file || !ws) return null;
    return app.server
      .call<FileView>(`/api/workspaces/${encodeURIComponent(ws.id)}/file?path=${encodeURIComponent(file)}`)
      .then((view) => {
        if (view.binary || view.text === null) return { head: file, body: `A binary file · ${view.size} bytes` };
        const lines = view.text.split("\n");
        const shown = lines.slice(0, FILE_PREVIEW_LINES);
        const wide = String(shown.length).length;
        const more = view.truncated || lines.length > shown.length ? `\n… ${view.lines} lines in all` : "";
        return { head: `${file} · ${view.lines} ${view.lines === 1 ? "line" : "lines"}`, body: shown.map((l, i) => `${String(i + 1).padStart(wide)}  ${l}`).join("\n") + more };
      })
      .catch(() => null);
  };
  let chatSearchSeq = 0;
  let chatSearchTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(chatSearchTimer));
  const chatItems = (query: string): PaletteItem[] => {
    const q = query.trim();
    const have = chatHits();
    if (q.length < 2) return [];
    if (have.q !== q) {
      const mine = ++chatSearchSeq;
      clearTimeout(chatSearchTimer);
      chatSearchTimer = setTimeout(() => {
        void app.server
          .call<ChatSearch>(`/api/sessions/search?q=${encodeURIComponent(q)}`)
          .then((found) => {
            if (mine !== chatSearchSeq) return;
            const names = new Map(found.workspaces.map((w) => [w.id, w.name]));
            setChatHits({
              q,
              items: found.results.map((r) => {
                const hit = r.hits.find((h) => h.kind !== "title") ?? r.hits[0];
                return {
                  id: `chats:${r.session.harnessId}:${r.session.id}`,
                  section: "Chats",
                  label: hit?.snippet ?? (r.session.title || "New chat"),
                  // A row whose words are the chat's title does not repeat it: the hint is then where and when, as the sidebar says it.
                  hint: [hit?.kind === "title" || !hit || sameWords(hit.snippet, r.session.title) ? (app.boot()?.harnesses.find((h) => h.id === r.session.harnessId)?.displayName ?? r.session.harnessId) : clip(r.session.title || "New chat", 22), names.get(r.session.workspaceId) ?? "", hit?.kind === "title" || !hit ? ago(r.session.updatedAt) : "", r.more > 0 ? `+${r.more}` : ""].filter(Boolean).join(" · "),
                  run: () => void app.openSession(r.session).then(() => {
                    // The chat is on screen: the first turn with the words is where the find lands, as it does from Ctrl+S.
                    setTimeout(() => {
                      const c = app.chat();
                      const all = c ? findTurns(buildTurns(c.items, c.status, c.runStartedAt), q, 30, c.workspace.path) : [];
                      const first = all[0];
                      if (first) { setLanded({ query: q, turnId: first.turnId, of: all.length > 1 ? `1/${all.length}` : undefined }); revealTurn(first.index, first.inWork); }
                    }, 150);
                  }),
                };
              }),
            });
          })
          .catch(() => mine === chatSearchSeq && setChatHits({ q, items: [] }));
      }, 220);
      return [];
    }
    return have.items;
  };

  /** The Timing picker's scale: the waterfall's own ticks as fractions of its axis, so the bars read against a time. */
  const timingAxis = (): Array<{ at: number; label: string }> | undefined => {
    const c = app.chat();
    const id = app.timingFor();
    if (!c || id === null) return undefined;
    const turn = buildTurns(c.items, c.status, c.runStartedAt).find((x) => x.prompt?.id === id);
    if (!turn) return undefined;
    const fall = turnWaterfall(turn, c.workspace.path, Date.now());
    return fall.total > 0 ? fall.ticks.map((tick) => ({ at: tick.ms / fall.total, label: tick.label.replace(" ", "") })) : undefined;
  };

  /** The title over Timing's figures: the start and the duration, over the tail "slowest" takes when a step is it. */
  const timingHead = (): string => {
    const c = app.chat();
    const id = app.timingFor();
    const turn = c && id !== null ? buildTurns(c.items, c.status, c.runStartedAt).find((x) => x.prompt?.id === id) : undefined;
    const anySlow = turn && c ? turnWaterfall(turn, c.workspace.path, Date.now()).rows.some((r) => r.slowest) : false;
    return `${"start".padStart(6)}  ${"took".padStart(6)}${anySlow ? " ".repeat(9) : ""}`;
  };

  /** The mark before a Timing row: the transcript's own mark for the call (✎ ⊞ › ⌕ ▤ ↗ ◈ in Unicode, Nerd Font glyphs when chosen; ≡ a plan, ◇ an MCP server, ✗ a failure), ▾ for thinking as its row has, ● for the answer, ↳ for a subagent run. */
  const timingMark = (row: { kind: string; chip?: ToolKindChip; failed?: boolean }) =>
    row.kind === "thinking" ? "▾" : row.kind === "reply" ? "●" : row.kind === "subagent" ? "↳" : callMark(row.failed === true, row.chip, row.chip?.category ?? "other");

  /** The conversation's theme: dimmed while a sheet floats over it (the sheet is the figure), so the list never cuts the work at full brightness. */
  const sceneTheme = () => (dialog() !== null ? dimmed(app.theme()) : app.theme());

  /** The run clock's whole seconds: the plan row shows nothing finer, so it rebuilds the turns once a second, not on every 100 ms tick. */
  const runSecond = createMemo(() => Math.floor(tick() / 10));

  /** The plan a run is working through, pinned above the composer while it runs: how many steps are done and the one under way (the first undone step when the harness marks none). */
  const planStrip = () => {
    const todos = app.chat()?.todos ?? [];
    const done = todos.filter((x) => /done|complete/.test(x.status)).length;
    if (todos.length === 0 || done === todos.length) return null;
    const now = todos.find((x) => /progress|active|doing/.test(x.status)) ?? todos.find((x) => !/done|complete/.test(x.status));
    // The run's own clock and counts ("1m 4s · 3 reads"), the Working line's figures, so they stay in view when that line has scrolled off.
    void runSecond();
    const c = app.chat();
    const turn = c ? [...buildTurns(c.items, c.status, c.runStartedAt)].reverse().find((x) => x.live) : undefined;
    const run = turn ? foldLabel(turn, Date.now()).replace(/^Working( · )?/, "") : "";
    return { done, total: todos.length, current: now?.text ?? "", run };
  };

  /** The Timing picker's rows: each model step, call and subagent run of one turn, where it started and how long it took (the web's waterfall, as a list). */
  const timingItems = (): PickerItem[] => {
    const c = app.chat();
    const id = app.timingFor();
    if (!c || id === null) return [];
    const turn = buildTurns(c.items, c.status, c.runStartedAt).find((x) => x.prompt?.id === id);
    if (!turn) return [];
    const fall = turnWaterfall(turn, c.workspace.path, Date.now());
    const unit = (ms: number) => atLabel(ms).replace(" ", "");
    /** "slowest" is a fixed tail on every row when any step is it, so the figures keep one right edge. */
    const anySlow = fall.rows.some((r) => r.slowest);
    const slowTail = (slowest: boolean) => (anySlow ? (slowest ? "  slowest" : " ".repeat(9)) : "");
    /** A time as a figure in one column: the number right-aligned, its unit in a fixed two-cell tail, so 1ms, 164ms and 1.1s line up on the digits. */
    const fig = (ms: number) => {
      const m = /^([\d.]+)(ms|s)$/.exec(unit(ms));
      return m ? `${(m[1] ?? "").padStart(4)}${(m[2] ?? "").padEnd(2)}` : unit(ms).padStart(6);
    };
    const section = fall.total > 0 ? `This turn took ${unit(fall.span)}` : "No times reported";
    const rows = fall.rows.map((row) => ({
      id: `timing:${row.id}`,
      section,
      label: `${"  ".repeat(row.depth)}${timingMark(row)} ${row.label}${row.running ? "  running" : ""}${row.extra ? `  ${row.extra}` : ""}`,
      hint: `${fig(row.start)}  ${fig(row.end - row.start)}${slowTail(row.slowest)}`,
      bar: fall.total > 0 ? ([row.start / fall.total, row.end / fall.total] as [number, number]) : undefined,
      barTone: row.slowest ? ("warn" as const) : undefined,
      run: () => {},
    }));
    // Time before the first step (a request waiting for an answer, a slow start) has no step of its own: name it, so the rows add up to the turn.
    const first = fall.rows.reduce((least, row) => Math.min(least, row.start), Number.POSITIVE_INFINITY);
    if (fall.total > 0 && Number.isFinite(first) && first >= 400) {
      rows.unshift({ id: "timing:before", section, label: "Before the first step", hint: `${fig(0)}  ${fig(first)}${slowTail(false)}`, bar: [0, first / fall.total], barTone: undefined, run: () => {} });
    }
    // And the time after the last step (the closing reply, the settle), so the rows add up to the turn's total.
    const last = fall.rows.reduce((most, row) => Math.max(most, row.end), 0);
    if (fall.total > 0 && fall.span - last >= 400) {
      rows.push({ id: "timing:after", section, label: "After the last step", hint: `${fig(last)}  ${fig(fall.span - last)}${slowTail(false)}`, bar: [last / fall.total, fall.span / fall.total], barTone: undefined, run: () => {} });
    }
    return rows;
  };

  /** The session's tree (Pi, omp): the path the chat is on, then the paths an edit or a retry left behind; Enter continues one in a new tab. Keyed by chat, so a second chat does not wear the first one's rows while it loads. */
  const [branchRead] = createResource(
    () => (dialog() === "branches" ? app.chat()?.chatId : undefined),
    (id) =>
      app.server
        .call<{ branches: BranchInfo[] }>(`/api/chats/${id}/branches`)
        .then((r) => ({ id, branches: r.branches }))
        .catch(() => ({ id, branches: [] as BranchInfo[] })),
  );
  const branchItems = (): PickerItem[] => {
    const read = branchRead();
    if (!read || read.id !== app.chat()?.chatId) return [];
    const prompts = (n: number) => `${n} ${n === 1 ? "prompt" : "prompts"}`;
    const rows: PickerItem[] = read.branches.map((b) => {
      // Two paths that share every prompt differ by their answer, so the answer's opening rides the hint where it cannot be clipped away.
      const sameAsk = !b.active && b.shared >= b.turns;
      return {
        id: `branch:${b.leafId}`,
        section: b.active ? "This chat" : "Left behind",
        label: clip(`${b.prompt || "(no prompt)"}${sameAsk && b.answer ? ` → ${b.answer}` : ""}`, 80),
        hint: [b.active ? prompts(b.turns) : sameAsk ? (b.answer ? clip(b.answer, 60) : "another answer") : b.shared > 0 ? `splits after prompt ${b.shared} of ${b.turns}` : prompts(b.turns), b.at ? ago(new Date(b.at).toISOString()) : ""].filter(Boolean).join(" · "),
        current: b.active,
        // The path the chat is on has nothing to continue: the cursor starts on a row Enter can use.
        inert: b.active,
        run: () => {
          setDialog(null);
          void app.openBranch(b.leafId);
          flash("Continuing that branch in a new tab");
        },
      };
    });
    return rows;
  };

  /** The file timeline (the web's Timeline dialog): each prompt's checkpoint, newest first; Enter opens the undo that puts the files back as they were then, and the preview says what changed since. */
  const [points] = createResource(
    () => (dialog() === "timeline" ? app.chat()?.chatId : undefined),
    (id) => app.server.call<{ points: CheckpointPoint[] }>(`/api/chats/${id}/checkpoints`).then((r) => r.points).catch(() => [] as CheckpointPoint[]),
  );
  const timelineItems = (): PickerItem[] => {
    const idle = !app.busy();
    return [...(points() ?? [])].reverse().map((pt) => ({
      id: `tl:${pt.turn}`,
      section: "Checkpoints",
      label: clip(pt.prompt.replace(/\s+/g, " ").trim() || `Message ${pt.turn}`, 80),
      hint: `Message ${pt.turn} · ${ago(new Date(pt.at).toISOString())}`,
      disabled: idle ? undefined : "Wait until the agent is idle",
      run: () => { setDialog(null); app.setUndoTurn(pt.turn); },
    }));
  };
  const timelinePreview = (item: PaletteItem): Promise<PreviewText | null> | null => {
    const turn = Number(item.id.replace("tl:", ""));
    const id = app.chat()?.chatId;
    if (!id || !Number.isFinite(turn)) return null;
    return app.server
      .call<CheckpointComparison>(`/api/chats/${id}/checkpoints/compare?from=${turn}&to=now`)
      .then((r) => {
        const n = r.files.length + r.more;
        const sign = { added: "+", deleted: "−", modified: "~" } as const;
        const lines = r.files.map((f) => `${sign[f.change]} ${f.path}${f.diff ? `  +${f.diff.added} −${f.diff.removed}` : f.note ? `  ${f.note}` : ""}`);
        if (r.more > 0) lines.push(`… and ${r.more} more`);
        return { head: n === 0 ? `Since message ${turn}: nothing changed` : `Since message ${turn}: ${n} ${n === 1 ? "file" : "files"} changed`, body: lines.join("\n") || "The files are as they were then." };
      })
      .catch(() => null);
  };

  /** Usage across every chat, the web dialog's figures as a list: totals, then by harness, model and the chats that used the most. */
  const [usageDays, setUsageDays] = createSignal(7);
  const [usage] = createResource(
    () => (dialog() === "usage" ? usageDays() : undefined),
    (days) => app.usageReport(days).catch(() => null),
  );
  const usageItems = (): PickerItem[] => {
    const r = usage();
    if (!r) return [];
    const head = `Last ${r.days} days`;
    type Figures = Parameters<typeof tokensOf>[0] & { cost: number; unpriced: number; calls: number };
    // One grammar down the sheet: tokens, then cost. Only the first row spells the word out.
    const fig = (t: Figures) => `${shortTokens(tokensOf(t))} · ${dollars(t.cost, t.calls > t.unpriced)}`;
    const words = (t: Figures) => `${shortTokens(tokensOf(t))} tokens · ${dollars(t.cost, t.calls > t.unpriced)}`;
    const share = cacheShare(r.totals);
    const row = (section: string, label: string, hint: string, bar?: [number, number], run?: () => void): PickerItem => ({ id: `usage:${section}:${label}`, section, label, hint, bar, run: run ?? (() => {}), ...(run ? {} : { inert: true }) });
    const tallest = Math.max(1, ...r.byDay.map((d) => tokensOf(d.totals)));
    const dayName = (day: string) => new Date(`${day}T12:00:00Z`).toLocaleDateString("en-US", { month: "short", day: "numeric", timeZone: "UTC" });
    // A run of days with nothing is one line, not a column of empty tracks.
    const days: PickerItem[] = [];
    const dayTokens = new Map<string, number>();
    const dayCost = new Map<string, number>();
    let idle: string[] = [];
    const flush = () => {
      if (idle.length === 0) return;
      // One short label (a range in the same month shares its month name) with the count as the hint, so a narrow sheet never cuts a date mid-word.
      const from = dayName(idle[0] as string);
      const to = dayName(idle[idle.length - 1] as string);
      const span = idle.length === 1 ? from : from.split(" ")[0] === to.split(" ")[0] ? `${from}–${to.split(" ")[1]}` : `${from}–${to}`;
      days.push(row("By day", `No use ${span}`, idle.length === 1 ? "" : `${idle.length} days`, [0, 0]));
      idle = [];
    };
    for (const d of r.byDay) {
      const total = tokensOf(d.totals);
      if (total === 0) idle.push(d.day);
      else {
        flush();
        const item = row("By day", dayName(d.day), fig(d.totals), [0, total / tallest]);
        dayTokens.set(item.id, total);
        dayCost.set(item.id, d.totals.cost);
        days.push(item);
      }
    }
    flush();
    // Rows are capped, but never silently: the oldest days past the cap fold into one line that says how many and how much, so the head's range is what the rows add up to.
    const MAX_DAY_ROWS = 14;
    if (days.length > MAX_DAY_ROWS) {
      const folded = days.splice(0, days.length - (MAX_DAY_ROWS - 1));
      days.unshift(row("By day", `Earlier days (${folded.length} rows)`, `${shortTokens(folded.reduce((n, f) => n + (dayTokens.get(f.id) ?? 0), 0))} · ${dollars(folded.reduce((n, f) => n + (dayCost.get(f.id) ?? 0), 0), true)}`, [0, 0]));
    }
    // The days as one strip of cells, a block a day scaled to the busiest and a dot for none; past 30 days, neighbours share a cell so it stays one line.
    const perCell = Math.max(1, Math.ceil(r.byDay.length / 30));
    const cells: number[] = [];
    for (let i = 0; i < r.byDay.length; i += perCell) cells.push(r.byDay.slice(i, i + perCell).reduce((n, d) => n + tokensOf(d.totals), 0));
    const busiest = Math.max(0, ...cells);
    const activity = cells.map((v) => (v === 0 ? "·" : sparkline([v], busiest))).join("");
    return [
      row(head, `${r.totals.sessions} ${r.totals.sessions === 1 ? "chat" : "chats"} · ${r.totals.calls} ${r.totals.calls === 1 ? "call" : "calls"}`, `${activity}  ${words(r.totals)}`),
      ...(share === null || share < 0.01 ? [] : [row(head, "Served from the prompt cache", `${Math.round(share * 100)}%`)]),
      ...days,
      // As the web dialog's bars: each harness and model's share of the busiest one, under the name the header and the composer use.
      ...r.byHarness.map((h) => row("By harness", app.boot()?.harnesses.find((x) => x.id === h.harnessId)?.displayName ?? h.harnessId, fig(h.totals), [0, tokensOf(h.totals) / Math.max(1, ...r.byHarness.map((x) => tokensOf(x.totals)))])),
      ...r.byModel.slice(0, 8).map((m) => row("By model", m.model, fig(m.totals), [0, tokensOf(m.totals) / Math.max(1, ...r.byModel.slice(0, 8).map((x) => tokensOf(x.totals)))])),
      // As the web's rows: the chat's harness, project and age beside its figures, and its share of the busiest chat as a bar.
      ...r.top.slice(0, 8).map((x) => {
        const meta = [app.boot()?.harnesses.find((h) => h.id === x.session.harnessId)?.displayName ?? x.session.harnessId, app.overview().workspaces.find((w) => w.id === x.session.workspaceId)?.name ?? "", ago(x.session.updatedAt)].filter(Boolean).join(" · ");
        // The provenance rides with the name, so every figure at the right is short and the tracks run long, whatever the chat.
        return row("Most used chats", `${clip(x.session.title || x.session.id, 22)} · ${meta}`, fig(x.totals), [0, tokensOf(x.totals) / Math.max(1, ...r.top.slice(0, 8).map((y) => tokensOf(y.totals)))], () => void app.openSession(x.session));
      }),
    ];
  };

  /** What waits in the harness's queue, steering first: Enter takes a message back into the composer to edit, and it leaves the queue. */
  const queueItems = (): PaletteItem[] => {
    const q = app.chat()?.queue;
    if (!q) return [];
    const row = (field: "steering" | "followUp", text: string, index: number): PaletteItem => ({
      id: `queue:${field}:${index}`,
      section: field === "steering" ? "Steering: sent at the next step" : "Follow-ups: sent when the run ends",
      label: text.replace(/\s+/g, " "),
      run: () => void app.dropQueued(field, index, true),
    });
    return [...q.steering.map((x, i) => row("steering", x, i)), ...q.followUp.map((x, i) => row("followUp", x, i))];
  };

  /** The harness's permission modes (Claude Code's acceptEdits, Codex's approval policy…), the mode in force checked; one that asks nothing is marked. */
  const permissionItems = (): PaletteItem[] => {
    const c = app.chat();
    if (!c?.capabilities.supportsPermissionMode) return [];
    return (c.config.permissionModes ?? []).map((m) => ({
      id: m.id,
      section: "Permission mode",
      label: m.caution ? `${m.label} ⚠` : m.label,
      hint: m.description,
      current: m.id === c.config.permissionMode,
      run: () => void app.configure({ permissionMode: m.id }),
    }));
  };

  /** Every session the server knows, newest first, under its project: the current project's first. */
  const historyItems = (): PaletteItem[] => {
    const { sessions, workspaces } = app.overview();
    const here = app.workspace()?.id;
    const c = app.chat();
    const name = (id: string) => app.boot()?.harnesses.find((h) => h.id === id)?.displayName ?? id;
    const project = (id: string | undefined) => workspaces.find((w) => w.id === id)?.name ?? "Other";
    const order = (id: string | undefined) => (id === here ? 0 : 1);
    return [...sessions]
      .sort((a, b) => order(a.workspaceId) - order(b.workspaceId) || (b.updatedAt ?? "").localeCompare(a.updatedAt ?? ""))
      .map((s) => ({
        id: `h:${s.id}`,
        section: project(s.workspaceId),
        label: s.title || "New chat",
        hint: [isBusy(s.status ?? "idle") ? "working" : ago(s.updatedAt), name(s.harnessId)].filter(Boolean).join(" · "),
        keywords: `${name(s.harnessId)} ${project(s.workspaceId)}`,
        current: c !== null && (c.sessionId === s.id || s.liveChatId === c.chatId),
        run: () => void app.openSession(s),
      }));
  };

  /** The history picker's preview: the session's last prompt and answer, from the server. */
  const historyPreview = (item: PaletteItem): Promise<PreviewText | null> | null => {
    const s = app.overview().sessions.find((x) => `h:${x.id}` === item.id);
    if (!s) return null;
    const name = app.boot()?.harnesses.find((h) => h.id === s.harnessId)?.displayName ?? s.harnessId;
    return app.preview(s).then((view) =>
      view
        ? {
            head: [name, `${view.turns} ${view.turns === 1 ? "turn" : "turns"}`, ago(s.updatedAt)].filter(Boolean).join(" · "),
            body: [view.prompt ? `› ${view.prompt}` : "", view.answer ?? ""].filter(Boolean).join("\n\n"),
          }
        : null,
    );
  };

  // One line: a chat is titled from its first prompt, which can run to several.
  const title = () => {
    const g = ghost();
    if (g) return g.title.replace(/\s+/g, " ").trim();
    const c = app.chat();
    if (!c) return app.workspace()?.name ?? "atui";
    return c.title.replace(/\s+/g, " ").trim() || "New chat";
  };

  // The terminal's own title and tab progress follow the shown chat and the sessions that ask for you.
  const terminal = createMemo(() => terminalState({ title: title(), busy: app.busy(), asking: app.overview().sessions.filter((s) => s.asking).length }), undefined, {
    equals: (a, b) => a.title === b.title && a.progress === b.progress,
  });
  createEffect(() => p.onTerminal?.(terminal()));

  // A dialog takes the conversation's place rather than drawing over it: OpenTUI paints a bordered box's own body
  // after a sibling overlay, so a floating picker lets the cards behind it through.
  const sheet = () => reviewing() || app.undoTurn() !== null || running() !== null || delegated() !== null || rail() || board() || team() || gitting() || hubbing() || shell();
  /** What the side panel leaves of the screen for a sheet. */
  const room = () => (sidebar() ? sideWidth() : RAIL_WIDTH);

  return (
    <AtuiContext.Provider value={app}>
      <box flexDirection="column" width="100%" height="100%">
        <box flexDirection="row" flexGrow={1}>
          <Show when={sidebar()} fallback={<SidebarRail asking={app.overview().sessions.filter((s) => s.asking).length} onExpand={() => setSidebar(true)} />}>
            <Sidebar
              active={focus() === "sidebar" && !dialog()}
              width={sideWidth()}
              tab={sideTab()}
              onTab={setSideTab}
              onCollapse={() => {
                setSidebar(false);
                leave();
              }}
              onOpened={() => leave("insert")}
              onLeave={() => leave("keep")}
              onProject={() => setDialog("history")}
              onTerminal={() => setShell(true)}
              vim={keybinds() === "vim"}
            />
          </Show>
          <box flexDirection="column" flexGrow={1}>
            <TabBar width={size().width - room()} />
            <box flexDirection="row" flexShrink={0} paddingLeft={2} paddingRight={2} border={["bottom"]} borderColor={t().border}>
              <text selectable={false} flexGrow={1} fg={t().text} wrapMode="none" truncate>
                <b>{title()}</b>
              </text>
              <Show when={!ghost() && app.chat()}>
                {(c) => (
                  <text selectable={false} flexShrink={0}>
                    <span style={{ fg: accentOf(t(), app.harness()?.accent) }}>{`${harnessGlyph(c().harnessId)} ${app.harness()?.displayName ?? c().harnessId}`}</span>
                    <span style={{ fg: t().muted }}>{" · "}</span>
                    <span style={{ fg: c().pending.length > 0 ? t().warn : c().status === "error" ? t().danger : isBusy(c().status) ? t().accent : t().ok }}>{c().pending.length > 0 ? "▲ " : "● "}</span>
                    <Show when={c().pending.length > 0}>
                      <span style={{ fg: t().warn }}>Waiting for you</span>
                    </Show>
                    <Show when={c().pending.length === 0 && isBusy(c().status)} fallback={c().pending.length > 0 ? null : <span style={{ fg: c().status === "error" ? t().danger : t().muted }}>{STATUS_LABEL[c().status]}</span>}>
                      <Shimmer text={STATUS_LABEL[c().status]} base={t().accent} glow={t().text} />
                    </Show>
                    {/* The line an agent set for its chat (set_status), as the web's header draws it: the state's word, and its own sentence while the pane is wide enough. */}
                    <Show when={app.overview().sessions.find((x) => x.liveChatId === c().chatId || x.id === c().sessionId)?.agentStatus}>
                      {(status) => (
                        <>
                          <span style={{ fg: t().muted }}>{" · "}</span>
                          <span style={{ fg: t().text2 }}>{`◈ ${size().width >= 110 ? clip(agentStatusText(status()), 44) : AGENT_STATUS_WORDS[status().state]}`}</span>
                        </>
                      )}
                    </Show>
                    <span style={{ fg: t().muted }}>{` · ${c().workspace.name}`}</span>
                  </text>
                )}
              </Show>
            </box>
            <Show
              when={sheet()}
              fallback={
                <box flexDirection="column" flexGrow={1}>
                  <Show
                    when={ghost()}
                    fallback={
                      <Show
                        when={hasPrompt()}
                        fallback={<Splash column={column()} keybinds={keybinds()} question={`What should ${app.harness()?.displayName ?? "the agent"} do in ${app.workspace()?.name ?? "this project"}?`} subtitle="It runs with its normal tools, as you, in this folder." />}
                      >
                        <ThemeOverride.Provider value={sceneTheme}>
                          <Transcript ref={(el) => (scroller = el as ScrollBoxRenderable)} showWork={showWork()} column={column} found={landed} />
                        </ThemeOverride.Provider>
                      </Show>
                    }
                  >
                    {(g) => <SwitchGhost title={g().title} harnessId={g().harnessId} column={column} />}
                  </Show>
                  <Show when={app.banner()}>
                    {(b) => (
                      <box flexShrink={0} paddingLeft={2} paddingRight={2}>
                        <text fg={b().level === "error" ? t().danger : b().level === "warning" ? t().warn : t().info} wrapMode="word">
                          {b().text}
                        </text>
                      </box>
                    )}
                  </Show>
                  <Show when={app.handoffStatus()}>
                    {(status) => (
                      <box flexShrink={0} paddingLeft={2} paddingRight={2}>
                        <text fg={t().info}>{`${status()}${app.handoffWriting() ? " · Esc stops" : ""}`}</text>
                      </box>
                    )}
                  </Show>
                  <Show when={app.chat()?.gone}>
                    {(gone) => (
                      <box flexShrink={0} paddingLeft={2}>
                        <text fg={t().warn}>{`${gone()} · ${leader("n", keybinds())} for a new chat`}</text>
                      </box>
                    )}
                  </Show>
                  <Toasts />
                  {/* A picker floats over the chat (the transcript stays drawn behind it) rather than taking its place. */}
                  <Show when={dialog() !== null}>
                    <box position="absolute" top={0} left={0} right={0} flexDirection="column">
                <Show when={dialog() === "palette"}>
                  <Picker title="Commands" placeholder="Search commands, sessions, thinking…" items={paletteItems()} onClose={() => setDialog(null)} firstHeading side={room()} />
                </Show>
                <Show when={dialog() === "models"}>
                  <Picker title="Model" placeholder="Search models…" items={modelItems()} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "harness"}>
                  <Picker title="Harness" placeholder="Search harnesses…" items={harnessItems()} onClose={() => setDialog(null)} firstHeading={hasPrompt()} side={room()} />
                </Show>
                <Show when={dialog() === "handoff"}>
                  <Picker title={`Hand off to ${handoffTo()?.displayName ?? "…"}`} placeholder="Choose how it continues…" items={handoffItems()} firstHeading noun={["choice", "choices"]} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "handoff-writer"}>
                  <Picker title="Writer for the summary" placeholder="Search harnesses…" items={writerItems()} noun={["harness", "harnesses"]} onClose={() => setDialog("handoff")} side={room()} />
                </Show>
                <Show when={dialog() === "handoff-writer-model"}>
                  <Picker title={`Model for ${writerHarness()?.displayName ?? "the writer"}`} placeholder="Search models…" empty={writerModels.loading ? "Reading the models…" : "No models to pick"} items={writerModelItems()} onClose={() => setDialog("handoff")} side={room()} />
                </Show>
                <Show when={dialog() === "handoff-model"}>
                  <Picker title={`Model for ${handoffTo()?.displayName ?? "…"}`} placeholder="Search models…" empty={handoffModels.loading ? "Reading the models…" : "No models to pick"} items={handoffModelItems()} onClose={() => setDialog("handoff")} side={room()} />
                </Show>
                <Show when={dialog() === "find"}>
                  <Picker title="Find in chat" placeholder="Type to find text in this chat…" items={[]} search={findItems} noun={["turn", "turns"]} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "timeline"}>
                  <Picker title="File timeline" placeholder="Search prompts…" empty={points.loading ? "Reading the checkpoints…" : "No file checkpoints in this chat yet"} items={timelineItems()} preview={timelinePreview} noun={["checkpoint", "checkpoints"]} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "compare"}>
                  <Picker title="Compare agents" placeholder="Pick who runs the draft…" items={[]} search={compareItems} empty="No agents available" firstHeading noun={["agent", "agents"]} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "race"}>
                  <Picker title={race()?.prompt ? `Comparison · ${clip(race()?.prompt ?? "", 60)}` : "Comparison"} placeholder="Enter opens an agent's chat; its Review shows what it changed…" items={[]} search={raceItems} preview={racePreview} empty={raceRead.loading || (raceRead() && !race()) ? "Reading the comparison…" : "This comparison is gone"} firstHeading noun={["row", "rows"]} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "worktrees"}>
                  <Picker title="Worktrees" placeholder="Type a name to make a worktree, or pick one to open a chat in…" items={[]} search={worktreeItems} empty={trees.loading ? "Reading the worktrees…" : "No worktrees yet: type a name to make one"} firstHeading noun={["worktree", "worktrees"]} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "files"}>
                  <Picker title="Open a file" placeholder="Type a file name…" items={[]} search={fileItems} preview={filePreview} noun={["file", "files"]} initialQuery={app.filePeek() ?? undefined} onClose={() => { app.setFilePeek(null); setDialog(null); }} side={room()} />
                </Show>
                <Show when={dialog() === "chats"}>
                  <Picker title="Search every chat" placeholder="Type to search every chat's words…" items={[]} search={chatItems} noun={["chat", "chats"]} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "permission"}>
                  <Picker title="Permission mode" placeholder="Search modes…" items={permissionItems()} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "timing"}>
                  <Picker title="Timing" placeholder="Search steps…" items={timingItems()} axis={timingAxis()} axisHead={timingHead()} firstHeading info onClose={() => { setDialog(null); app.setTimingFor(null); }} side={room()} />
                </Show>
                <Show when={dialog() === "usage"}>
                  <Picker softBars title="Usage across chats" tabHint={`Tab ${usageDays() === 7 ? "30" : usageDays() === 30 ? "90" : "7"} days`} placeholder={usage.loading ? "Reading every session…" : "Search usage…"} items={usageItems()} firstHeading onTab={() => setUsageDays((d) => (d === 7 ? 30 : d === 30 ? 90 : 7))} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "branches"}>
                  <Picker title="Branches" placeholder="Search the session's paths…" empty={branchRead.loading ? "Reading the session…" : "No paths to show yet. Retry or edit a prompt to leave one behind"} items={branchItems()} firstHeading noun={["path", "paths"]} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "presets"}>
                  <Picker title="Presets" tabHint={app.forgotten() ? "x forget · u undo" : "x forget"} placeholder="Search presets…" empty="No presets yet" items={presetItems()} firstHeading onRowKey={(key, item) => { if (key === "u" && app.forgotten()) { const back = app.restorePreset(); if (back) flash(`“${back.name}” is back`); return true; } const name = /^preset:(.+)$/.exec(item?.id ?? "")?.[1]; if (key !== "x" || !name || name === "save") return false; app.dropPreset(name); flash("Forgotten · u puts it back"); return true; }} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "preset-save"}>
                  <Picker title="Save a preset" placeholder="Name it (Explore, Review, Deep work…)" items={[]} search={presetSaveItems} count={false} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "queue"}>
                  <Picker title="Queued messages · x removes" placeholder="Search queued messages…" empty="No queued messages: a steering or follow-up message parks here" items={queueItems()} firstHeading onRowKey={(key, item) => { const m = /^queue:(steering|followUp):(\d+)$/.exec(item?.id ?? ""); if (key !== "x" || !m) return false; void app.dropQueued(m[1] as "steering" | "followUp", Number(m[2]), false); return true; }} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "thinking"}>
                  <Picker title="Thinking" placeholder="Search levels…" items={thinkingItems()} onClose={() => setDialog(null)} side={room()} />
                </Show>
                <Show when={dialog() === "run"}>
                  <Picker
                    title="Run a command from the answer"
                    placeholder="Search commands…"
                    firstHeading
                    items={runnables().map((r, i) => ({
                      id: `run:${i}`,
                      section: `In ${app.chat()?.workspace.name ?? "the project"}, with ${r.shell}`,
                      label: `$ ${r.command}`,
                      run: () => void runOne(r.command, r.shell),
                    }))}
                    onClose={() => setDialog(null)}
                    side={room()}
                  />
                </Show>
                <Show when={dialog() === "history"}>
                  <Picker title="History" placeholder="Search sessions, projects, harnesses…" items={historyItems()} onClose={() => setDialog(null)} firstHeading preview={historyPreview} side={room()} />
                </Show>
                    </box>
                  </Show>
                  <Show when={app.busy() && planStrip()}>
                    {(plan) => (
                      <box flexDirection="column" width={column()} alignSelf="center" backgroundColor={t().surface} onMouseDown={() => setPlanOpen(!planOpen())}>
                        <Show when={planOpen()}>
                          <For each={(app.chat()?.todos ?? []).slice(0, PLAN_ROWS)}>
                            {(todo) => {
                              const done = /done|complete/.test(todo.status);
                              const now = /progress|active|doing/.test(todo.status);
                              return (
                                <text selectable={false} wrapMode="none" truncate fg={done ? t().muted : t().text} paddingLeft={4}>
                                  <span style={{ fg: done ? t().ok : now ? t().accent : t().muted }}>{done ? "✓ " : now ? "◐ " : "○ "}</span>
                                  {todo.text}
                                </text>
                              );
                            }}
                          </For>
                        </Show>
                        <box flexDirection="row" paddingLeft={2} paddingRight={2}>
                          <text selectable={false} flexGrow={1} wrapMode="none" truncate fg={t().muted}>
                            <span style={{ fg: t().accent }}>{"≡ "}</span>
                            <span style={{ fg: t().text2 }}>{`${plan().done}/${plan().total}`}</span>
                            <span style={{ fg: t().accent }}>{"  ◐ "}</span>
                            <span style={{ fg: t().text }}>{plan().current}</span>
                            {plan().run ? <span style={{ fg: t().muted }}>{`  ·  ${plan().run}`}</span> : null}
                          </text>
                          {/* The expander sits at the band's right edge, where every sheet's key hints do. */}
                          <text selectable={false} flexShrink={0} fg={t().text2}>{planOpen() ? "▾" : "▸"}</text>
                        </box>
                      </box>
                    )}
                  </Show>
                  <Composer
                        status={{ mode: keybinds() === "vim" ? (normal() ? "normal" : "insert") : null, leader: leaderOn() ? leaderPrefix(keybinds()) : null, note: hint() }}
                        focused={focus() === "composer" && !dialog() && !normal() && app.undoTurn() === null && !reviewing() && !running()}
                        compactChoice={compactChoice()}
                        onCompactChoice={setCompactChoice}
                        onPick={setDialog}
                        onGit={() => { setGitting(true); void app.openGit(); }}
                        onContext={() => setRail(true)}
                        column={column()}
                        keybinds={keybinds()}
                        card={(() => { const request = pending(); return request ? () => <RequestCard request={request} more={(app.chat()?.pending.length ?? 1) - 1} active={focus() === "composer" && !dialog()} column={column()} /> : undefined; })()}
                        ref={(el) => (composer = el)}
                      />
                </box>
              }
            >
              <box flexDirection="column" flexGrow={1}>
                <Show when={running()}>
                  {(r) => (
                    <RunOutput
                      command={r().command}
                      result={r().result}
                      onAdd={() => {
                        const done = r().result;
                        // Close the sheet first: it stands where the composer does, so the composer is only there to fill once it goes.
                        setRunning(null);
                        if (done) appendToComposer(`${runForMessage(r().command, done.output, runStatus(done))}\n\n`);
                      }}
                      onClose={() => setRunning(null)}
                      side={room()}
                    />
                  )}
                </Show>
                <Show when={reviewing()}>
                  <ReviewView onClose={() => setReviewing(false)} />
                </Show>
                <Show when={gitting()}>
                  <GitView onClose={() => setGitting(false)} />
                </Show>
                <Show when={shell()}>
                  <TerminalView onClose={() => setShell(false)} />
                </Show>
                <Show when={hubbing()}>
                  <GitHubView onClose={() => setHubbing(false)} />
                </Show>
                <Show when={delegated()}>
                  {(open) => (
                    <DelegatedView
                      side={room()}
                      initialTaskId={open().taskId ?? null}
                      onClose={() => setDelegated(null)}
                      onOpenChat={(chatId) => {
                        setDelegated(null);
                        void app.openChat(chatId);
                      }}
                    />
                  )}
                </Show>
                <Show when={rail()}>
                  <ContextRailView
                    side={room()}
                    onClose={() => setRail(false)}
                    onRace={(id) => {
                      setRail(false);
                      openRace(id);
                    }}
                    onChat={(chatId) => {
                      setRail(false);
                      void app.openChat(chatId);
                    }}
                    onTask={(taskId) => {
                      setRail(false);
                      setDelegated({ taskId });
                    }}
                    onTool={(toolId) => {
                      setRail(false);
                      revealTool(toolId);
                    }}
                    onReview={() => {
                      setRail(false);
                      setReviewing(true);
                    }}
                    onUsage={() => {
                      setRail(false);
                      setSidebar(true);
                      setSideTab("info");
                      leave();
                    }}
                  />
                </Show>
                <Show when={board()}>
                  <BoardView
                    side={room()}
                    onClose={() => setBoard(false)}
                    onOpenSession={(session) => {
                      setBoard(false);
                      void app.openSession(session);
                    }}
                  />
                </Show>
                <Show when={team()}>
                  <TeamView
                    side={room()}
                    onClose={() => setTeam(false)}
                    onOpenSession={(session) => {
                      setTeam(false);
                      void app.openSession(session);
                    }}
                  />
                </Show>
                <Show when={app.undoTurn()}>{(turn) => <UndoDialog turn={turn()} onClose={() => app.setUndoTurn(null)} side={room()} />}</Show>
                <Instruments />
              </box>
            </Show>
          </box>
        </box>
        <Show when={leaderOn() && !dialog()}>
          <WhichKey
            state={{ o: thoughts() ? "shown" : "folded", b: sidebar() ? "on" : "off", i: sidebar() && sideTab() === "info" ? "on" : "off", e: showWork() ? "on" : "off", v: keybinds() === "vim" ? "emacs" : "vim", g: app.glass() ? "on" : "off" }}
            onPick={(k) => {
              setLeaderOn(false);
              runLeader(k);
            }}
          />
        </Show>
      </box>
    </AtuiContext.Provider>
  );
}
