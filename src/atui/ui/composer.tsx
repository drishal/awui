// The composer (OpenCode's prompt box, with the web UI's chips): Enter sends,
// Shift+Enter or Ctrl+J adds a line; while the agent works Enter steers. A
// "/" opens the command menu, with the best match's rest shown dim after the
// cursor; an "@" opens the project's files. C-v attaches an image from
// the clipboard, and image files dropped on the terminal (pasted as their
// paths) attach too: numbered thumbnails above the box, Backspace in an
// empty box takes the last one off. The line under it names the
// harness, model and thinking level, the context used (with its recent
// history as a sparkline, green to amber to red as it fills, and a sweep while
// it compacts), whether the next message compacts first, and while the agent
// writes, how fast (tokens a second, with their own sparkline).
import { createEffect, createMemo, createSignal, For, Index, on, onCleanup, Show, type JSX } from "solid-js";
import { createHostClipboard, decodePasteBytes, type HostClipboardService, type TextareaRenderable } from "@opentui/core";
import { useKeyboard, usePaste } from "@opentui/solid";
import { IMAGE_MIME_TYPES, MAX_IMAGES, type GitStatus, type SavedPrompt, type SlashCommand } from "../../shared/protocol.js";
import { appCommands, isSkill, mergeCommands, sideCommand, skillMenu, skillName, slashMenu } from "../../web/commands.js";
import { blanks, matchPrompts, nextBlank, promptGist } from "../../web/prompt-blanks.js";
import { levelTitle } from "../../web/config-summary.js";
import { recallStep, sentPrompts, type Recall } from "../../web/prompt-history.js";
import { applyMention, ghostCompletion, mentionAt } from "../assist.js";
import { streamedChars, tokens, clip } from "../format.js";
import { leader, type KeybindStyle } from "../keys.js";
import { mix, shimmer, sparkline, streamRate } from "../fx.js";
import { attachmentFrom, attachmentFromFile, byteSize, clipboardImageByTool, imagePathsFromPaste, type PendingImage } from "../images.js";
import { harnessGlyph } from "../neat.js";
import { accentOf, contextTone } from "../theme.js";
import { icon } from "../icons.js";
import { fitFooter, spendWords } from "../footer.js";
import { useAtui, useTheme } from "./context.js";
import { Shimmer } from "./fx.js";
import { JobsStrip } from "./job.js";
import { tick } from "./ticker.js";

/** From this share of the context the composer offers to compact first, and from this one it starts on. */
export const COMPACT_OFFER = 50;
export const COMPACT_DEFAULT = 80;

/** The rate is measured over this much of the stream, and its sparkline keeps a sample every half second. */
const RATE_WINDOW_MS = 2000;
const RATE_EVERY_TICKS = 5;
const RATE_SAMPLES = 12;

/** Cells in the sweep drawn while the context compacts. */
const SWEEP_CELLS = 8;

/** While compacting: a band of light running right to left over a bar, as the history is pressed down. */
function CompactSweep() {
  const t = useTheme();
  const colors = () => shimmer(SWEEP_CELLS, tick(), mix(t().bg, t().border, 0.8), t().accent, 3).reverse();
  return <Index each={colors()}>{(c) => <span style={{ fg: c() }}>━</span>}</Index>;
}

/** The host clipboard (Wayland, X11, macOS), opened on the first C-v. */
let clipboard: HostClipboardService | null = null;

export function Composer(p: {
  focused: boolean;
  compactChoice: boolean | null;
  onCompactChoice: (on: boolean | null) => void;
  /** The existing agent, model, and thinking labels open their own pickers. */
  onPick: (picker: "harness" | "models" | "thinking" | "permission" | "queue") => void;
  onGit: () => void;
  /** A click on the context figure (or the rate beside it) opens the active-work panel, as C-x p does. */
  onContext: () => void;
  /** What the status bar used to say, now in the footer: vim's mode, a waiting leader, a passing hint. */
  status: { mode: "normal" | "insert" | null; leader: string | null; note: string | null };
  /** The conversation's column: the card draws at it, while the footer under it stays the pane's status line. */
  column: number;
  /** The keybind style, so the footer's compact-first cue names the right leader. */
  keybinds: KeybindStyle;
  /** A request the agent is waiting on: its card takes the input's place, and the footer stays under it so the model, mode and context do not vanish while an approval asks. */
  card?: () => JSX.Element;
  ref: (el: TextareaRenderable) => void;
}) {
  const app = useAtui();
  const t = useTheme();
  let area: TextareaRenderable | undefined;

  // Images waiting to go with the next message.
  const [images, setImages] = createSignal<PendingImage[]>([]);
  const warn = (text: string) => app.setBanner({ level: "warning", text });
  const addImages = (found: Array<PendingImage | string>) => {
    const ok = found.filter((f): f is PendingImage => typeof f !== "string");
    const why = found.find((f): f is string => typeof f === "string");
    if (why) warn(why);
    if (ok.length === 0) return;
    if (images().length + ok.length > MAX_IMAGES) warn(`At most ${MAX_IMAGES} images go with one message`);
    setImages((list) => [...list, ...ok].slice(0, MAX_IMAGES));
  };
  // A paste that is image files (a drop) or image bytes attaches them; anything else is text, as usual.
  usePaste((event) => {
    if (!p.focused) return;
    if (event.metadata?.kind === "binary" && event.metadata.mimeType?.startsWith("image/")) {
      event.preventDefault();
      addImages([attachmentFrom(event.bytes)]);
      return;
    }
    const files = imagePathsFromPaste(decodePasteBytes(event.bytes), app.workspace()?.path ?? process.cwd());
    if (!files) return;
    event.preventDefault();
    void Promise.all(files.map(attachmentFromFile)).then(addImages);
  });
  const pasteClipboardImage = async () => {
    clipboard ??= createHostClipboard();
    const read = await clipboard.read({ preferredTypes: [...IMAGE_MIME_TYPES] as [string, ...string[]] }).catch(() => null);
    if (read?.status === "read" && read.representation.mimeType.startsWith("image/")) return addImages([attachmentFrom(read.representation.bytes)]);
    // OpenTUI's reader is not in every build: wl-paste or xclip then.
    const byTool = read?.status === "empty" || read?.status === "read" ? "empty" : await clipboardImageByTool(process.env);
    if (byTool instanceof Uint8Array) addImages([attachmentFrom(byTool)]);
    else if (byTool === "empty") warn("No image on the clipboard (paste text with C-S-v)");
    else warn("Cannot read the clipboard: install wl-clipboard (Wayland) or xclip (X11)");
  };

  // The "/" menu: open while the first word is typed; ↑/↓ move, Tab completes, Esc closes.
  // "$" is the skills' own (where the harness has any), "#" the saved prompts (the server's, shared with the browser).
  const [text, setText] = createSignal("");
  const [commands, setCommands] = createSignal<SlashCommand[] | null>(null);
  const [saved, setSaved] = createSignal<SavedPrompt[] | null>(null);
  const [menuIndex, setMenuIndex] = createSignal(0);
  const [dismissed, setDismissed] = createSignal(false);
  const slash = () => /^\/(\S*)$/.exec(text())?.[1];
  const skillQuery = () => /^\$(\S*)$/.exec(text())?.[1];
  const promptQuery = () => /^#(\S*)$/.exec(text())?.[1];
  const kind = (): "slash" | "skill" | "prompt" | null => {
    if (!p.focused || dismissed()) return null;
    if (slash() !== undefined) return "slash";
    if (skillQuery() !== undefined && (commands() ?? []).some(isSkill)) return "skill";
    if (promptQuery() !== undefined && (saved()?.length ?? 0) > 0) return "prompt";
    return null;
  };
  const menuOpen = () => kind() !== null;
  const promptMatches = createMemo(() => (kind() === "prompt" ? matchPrompts(saved() ?? [], promptQuery() ?? "").slice(0, 8) : []));
  const menu = createMemo(() => {
    const k = kind();
    if (k === "slash") return slashMenu(commands() ?? appCommands(app.features()), slash() ?? "").slice(0, 8);
    if (k === "skill") return skillMenu(commands() ?? [], skillQuery() ?? "").slice(0, 8);
    if (k === "prompt") return promptMatches().map((sp): SlashCommand => ({ name: sp.name, description: promptGist(sp), source: "saved" }));
    return [];
  });
  // A memo, not the chat itself: `on()` runs on every change of its source's signals, and the chat changes with
  // each streamed event, which emptied the list mid-run (the / menu fell back to awui's own commands).
  const chatId = createMemo(() => app.chat()?.chatId);
  createEffect(on(chatId, () => setCommands(null)));
  // A queued message pulled back from the queue picker: its text becomes the draft (Enter queues it again, as the web's edit does).
  createEffect(() => {
    const back = app.pullback();
    if (back === null) return;
    app.setPullback(null);
    area?.setText(back);
    area?.gotoBufferEnd();
  });
  // Asked for once each is first wanted: the commands (and skills), and the saved prompts.
  const wantsCommands = () => p.focused && (slash() !== undefined || skillQuery() !== undefined);
  createEffect(
    on(
      () => p.focused && promptQuery() !== undefined,
      (want) => {
        if (!want || saved() !== null) return;
        app.server
          .call<{ prompts: SavedPrompt[] }>("/api/prompts")
          .then((r) => setSaved(r.prompts))
          .catch(() => setSaved([]));
      },
    ),
  );
  createEffect(
    on(wantsCommands, (open) => {
      const c = app.chat();
      if (!open || commands() !== null) return;
      // The server's own flags gate its app commands here: an older one has no /btw to offer.
      if (!c) return setCommands(mergeCommands([], app.features()));
      app.server
        .call<{ commands: SlashCommand[] }>(`/api/chats/${c.chatId}/commands`)
        .then((r) => setCommands(mergeCommands(r.commands, app.features())))
        .catch(() => setCommands(mergeCommands([], app.features())));
    }),
  );
  createEffect(
    on([slash, skillQuery, promptQuery], ([a, b, c]) => {
      setMenuIndex(0);
      if (a === undefined && b === undefined && c === undefined) setDismissed(false);
    }),
  );
  /** A saved prompt in place of the draft, its first blank selected to type over. */
  const insertPrompt = (value: string) => {
    area?.setText(value);
    const first = blanks(value)[0];
    if (first) area?.setSelection(first.start, first.end);
    else area?.gotoBufferEnd();
  };
  const complete = (c: SlashCommand) => {
    if (kind() === "prompt") {
      const sp = promptMatches().find((x) => x.name === c.name);
      if (sp) insertPrompt(sp.text);
      return;
    }
    area?.setText(`/${c.name} `);
    area?.gotoLineTextEnd();
  };
  const menuName = (c: SlashCommand) => (kind() === "skill" ? `$${skillName(c)}` : kind() === "prompt" ? `#${c.name}` : `/${c.name}`);
  const ghost = () => (kind() === "slash" && menu().length > 0 && !text().includes("\n") ? ghostCompletion(text(), menu()[menuIndex()]) : "");

  // The "@" menu: the project's files matching what follows the @, asked for as you type.
  const mention = () => (p.focused ? mentionAt(text()) : null);
  const [files, setFiles] = createSignal<string[]>([]);
  const [fileIndex, setFileIndex] = createSignal(0);
  const [filesDismissed, setFilesDismissed] = createSignal(false);
  let fileTimer: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on(
      () => mention()?.query,
      (q) => {
        clearTimeout(fileTimer);
        setFileIndex(0);
        if (q === undefined) {
          setFiles([]);
          setFilesDismissed(false);
          return;
        }
        fileTimer = setTimeout(() => {
          void app.searchFiles(q).then((list) => {
            if (mention()?.query === q) setFiles(list.slice(0, 8));
          });
        }, 80);
      },
    ),
  );
  onCleanup(() => clearTimeout(fileTimer));
  const fileMenu = () => (mention() && !filesDismissed() ? files() : []);
  const pickFile = (file: string) => {
    area?.setText(applyMention(text(), file));
    area?.gotoBufferEnd();
  };

  useKeyboard((key) => {
    if (!p.focused || key.defaultPrevented) return;
    if (key.ctrl && !key.meta && key.name === "v") {
      key.preventDefault();
      void pasteClipboardImage();
    } else if (key.name === "backspace" && images().length > 0 && !(area?.plainText ?? "")) {
      key.preventDefault();
      setImages((list) => list.slice(0, -1));
    }
  });
  useKeyboard((key) => {
    if (fileMenu().length === 0 || key.defaultPrevented) return;
    const list = fileMenu();
    if (key.name === "escape") {
      key.preventDefault();
      setFilesDismissed(true);
    } else if (key.name === "up" || key.name === "down") {
      key.preventDefault();
      setFileIndex((i) => (i + (key.name === "down" ? 1 : -1) + list.length) % list.length);
    } else if (key.name === "tab" || (key.name === "return" && !key.shift)) {
      key.preventDefault();
      const file = list[fileIndex()];
      if (file) pickFile(file);
    }
  });
  useKeyboard((key) => {
    if (!menuOpen() || key.defaultPrevented || menu().length === 0) return;
    if (key.name === "escape") {
      key.preventDefault();
      setDismissed(true);
    } else if (key.name === "up" || key.name === "down") {
      key.preventDefault();
      setMenuIndex((i) => (i + (key.name === "down" ? 1 : -1) + menu().length) % menu().length);
    } else if (key.name === "tab") {
      key.preventDefault();
      const c = menu()[menuIndex()];
      if (c) complete(c);
    } else if (key.name === "return" && !key.shift) {
      const c = menu()[menuIndex()];
      // A command typed in full that takes nothing runs on Enter, and so does a bare `/btw` (it
      // reopens the latest side chat); otherwise Enter completes it.
      const bare = c && kind() === "slash" && c.name === slash() && (!c.hint || sideCommand(`/${c.name}`) !== null);
      if (c && !bare) {
        key.preventDefault();
        complete(c);
      }
    }
  });

  // ↑ in an empty box walks back through this chat's sent prompts, ↓ forward and, past the newest, empties it
  // (the web composer's and Tern's recall, one function). The walk ends the moment the text is edited.
  let recall: Recall | null = null;
  useKeyboard((key) => {
    if (!p.focused || key.defaultPrevented || menuOpen() || fileMenu().length > 0 || !area) return;
    if ((key.name !== "up" && key.name !== "down") || key.shift || key.ctrl || key.meta) return;
    const c = app.chat();
    if (!c) return;
    const step = recallStep(sentPrompts(c.items), recall, key.name, area.plainText, area.cursorOffset);
    if (!step) return;
    key.preventDefault();
    recall = step.recall;
    area.setText(step.text);
    area.gotoBufferEnd();
  });

  // A saved prompt's blanks: Tab to the next, Shift+Tab back (unless the only one is already selected).
  useKeyboard((key) => {
    if (!p.focused || key.defaultPrevented || menuOpen() || key.name !== "tab" || !area) return;
    const value = area.plainText;
    const at = area.cursorOffset;
    const blank = nextBlank(value, key.shift ? Math.max(0, at - 1) : at, key.shift);
    if (!blank || (blank.end === at && blanks(value).length === 1)) return;
    key.preventDefault();
    area.setSelection(blank.start, blank.end);
  });

  const percent = () => app.chat()?.context?.percent ?? null;
  const offer = createMemo(() => {
    const c = app.chat();
    return Boolean(c && c.capabilities.supportsCompact && c.context?.tokens != null && (percent() ?? 0) >= COMPACT_OFFER && !app.busy());
  });
  const compactFirst = () => offer() && (p.compactChoice ?? (percent() ?? 0) >= COMPACT_DEFAULT);

  // Edit on a past prompt: its text comes in here, and Enter replaces the prompt with what is then typed.
  createEffect(
    on(app.editing, (e) => {
      if (!e || !area) return;
      area.setText(e.item.text);
      area.gotoBufferEnd();
      // Edit was a click in the transcript, which took the focus: the typing that follows is for here.
      area.focus();
    }),
  );

  const submit = async () => {
    const text = area?.plainText ?? "";
    const attached = images();
    const editing = app.editing();
    if (editing) {
      if (!text.trim()) return;
      area?.clear();
      if (await app.rerun(editing.through, editing.item, text)) app.setEditing(null);
      else if (area && !area.plainText) area.setText(text);
      return;
    }
    if (!text.trim() && attached.length === 0) return;
    area?.clear();
    setImages([]);
    const ok = await app.send(text, { ...(compactFirst() ? { compactFirst: true } : {}), ...(attached.length > 0 ? { images: attached } : {}) });
    if (ok) p.onCompactChoice(null);
    else {
      if (area && !area.plainText) area.setText(text);
      if (images().length === 0) setImages(attached);
    }
  };

  const placeholder = () => {
    const c = app.chat();
    if (!c) return `Ask ${app.harness()?.displayName ?? "the agent"} to…`;
    if (c.status === "running") return c.capabilities.supportsSteer ? "Steer the agent (Enter) · Esc Esc stops" : "Queue a follow-up (Enter) · Esc Esc stops";
    return "Message the agent…";
  };

  const tone = () => contextTone(t(), percent() ?? 0, app.chat()?.context?.tokens);
  // What waits to go: steering and follow-ups the harness holds. A count, since the queue itself is its own picker.
  const queued = () => (app.chat()?.queue.steering.length ?? 0) + (app.chat()?.queue.followUp.length ?? 0);

  /** A repo's state in one word: what is uncommitted, or nothing. */
  const gitWord = (g: GitStatus) => g.counts.conflicts > 0 ? `${g.counts.conflicts} conflicted` : g.files.length === 0 ? "clean" : `${g.files.length} changed`;

  // The right side of the footer, as strings, so the same text is both measured and drawn. The footer stays one
  // line and never wraps: under a narrow pane whole segments leave (least important first) rather than any being cut:
  // the run's tokens, the context's sparkline, the chat's spend, the write rate, git's counts, the offer, then the
  // branch, so the context figure is the last to go. The window's own size rides beside the share at every context size, as Active work words it.
  const gitBranchText = (g: GitStatus) => ` ⑂ ${g.branch ?? `detached ${g.head ?? ""}`} ${g.upstream && (g.ahead > 0 || g.behind > 0) ? `${g.ahead > 0 ? ` ↑${g.ahead}` : ""}${g.behind > 0 ? ` ↓${g.behind}` : ""}` : ""}`;
  const gitCountsText = (g: GitStatus) => `${g.added + g.removed > 0 ? ` +${g.added} −${g.removed}` : ""} ${gitWord(g)}  `;
  const rateText = () => (app.chat()?.status === "running" && (rate() ?? 0) >= 1 ? `~${Math.round(rate() ?? 0)} tok/s ${rates().length > 1 ? `${sparkline(rates())}  ` : ""}` : "");
  // The chat's spend, where the eye already is (pi's statusline carries it): a price and the cache's share, each only when known.
  const spendText = () => {
    const words = spendWords(app.chat()?.usage);
    return words ? `${words}  ` : "";
  };
  // The run's tokens in and out, once the chat has any (`in 20k · out 400`). The chat's spend rides beside it;
  // both are the first to go under a narrow pane, so a tight footer keeps what steers (chips, git, ctx).
  const tokensText = () => {
    const usage = app.chat()?.usage;
    return usage && usage.input + usage.cachedInput + usage.output > 0 ? `in ${tokens(usage.input + usage.cachedInput)} · out ${tokens(usage.output)}  ` : "";
  };
  const offerText = () => (offer() ? `${compactFirst() ? "compact first" : "full history"} ${tokens(app.chat()?.context?.tokens ?? 0)} (${leader("f", p.keybinds)})  ` : "");
  const sparkText = () => (app.contextHistory().length > 1 ? `${sparkline(app.contextHistory().slice(-12), 100)} ` : "");
  const ctxText = () => (percent() !== null ? `ctx ${Math.round(percent() ?? 0)}%` : "");
  // The window's own size beside the share (Active work's "24k of 100k 24%"), at every context size and not only past heavy: one figure with the share, the same warn tone, yielding first when the two no longer fit.
  const winText = () => {
    const ctx = app.chat()?.context;
    if (ctx?.tokens == null || !ctx.window) return "";
    return `${tokens(ctx.tokens)}/${tokens(ctx.window)}${percent() !== null ? " " : ""}`;
  };
  // The harness chip keeps its mark and colour on a narrow pane and shortens its name to five characters from 76 columns down and gives it up below 54 (the model chip beside it names the same thing); the permission chip shortens to its first word below 72, so the level chip keeps its noun and the model's name stays whole.
  const harnessWord = () => (p.column >= 76 ? `${app.harness()?.displayName ?? "—"} ` : p.column >= 54 ? `${clip(app.harness()?.displayName ?? "—", 5)} ` : "");
  const thinkWord = () => "Think ";
  // The permission chip is the first to give up words: "Ask first" is "Ask" below 72 columns (Shift+Tab flashes the whole name), so the level chip never has to lose its noun.
  const permissionLabel = () => {
    const label = caps()?.supportsPermissionMode ? app.chat()?.config.permissionModes?.find((m) => m.id === app.chat()?.config.permissionMode)?.label : undefined;
    return label && p.column < 72 ? (label.split(" ")[0] ?? label) : label;
  };
  const kept = () => {
    const g = app.git();
    const chips = ` ${harnessGlyph(app.harness()?.id ?? "")} ${harnessWord()}▾ `.length + (caps()?.supportsThinkingLevel && words().level ? ` ${thinkWord()}${levelTitle(words().level ?? "")} ▾ `.length + 1 : 0) + (permissionLabel() ? ` ${permissionLabel()} ▾ `.length + 1 : 0) + (p.status.mode ? 14 : 0) + (queued() > 0 ? `  +${queued()} queued`.length : 0) + (p.status.note ? p.status.note.length + 2 : 0);
    // The model's name keeps a dozen cells; what the chips and it leave is the right side's.
    const budget = p.column - 2 - chips - 14;
    return fitFooter(
      [
        { id: "git", width: g ? gitBranchText(g).length : 0, rank: 2 },
        { id: "offer", width: offerText().length, rank: 3 },
        { id: "counts", width: g ? gitCountsText(g).length : 0, rank: 4 },
        { id: "rate", width: rateText().length, rank: 5 },
        { id: "spend", width: spendText().length, rank: 5.5 },
        { id: "spark", width: sparkText().length, rank: 6 },
        { id: "tokens", width: tokensText().length, rank: 7 },
        { id: "ctx", width: ctxText().length + 2, rank: 1 },
        { id: "win", width: winText().length, rank: 1 },
      ],
      budget,
    );
  };

  // How fast the agent writes: what the turn has streamed, sampled on the clock while it runs.
  const [rate, setRate] = createSignal<number | null>(null);
  const [rates, setRates] = createSignal<number[]>([]);
  let samples: Array<[number, number]> = [];
  let sampled: string | null = null;
  createEffect(
    on(tick, (n) => {
      const c = app.chat();
      // Another chat shown: its rate starts over.
      if (c?.chatId !== sampled) samples = [];
      sampled = c?.chatId ?? null;
      if (!c || c.status !== "running") {
        if (samples.length > 0 || rate() !== null) {
          samples = [];
          setRate(null);
          setRates([]);
        }
        return;
      }
      const now = Date.now();
      samples.push([now, streamedChars(c.items)]);
      samples = samples.filter(([at]) => now - at <= RATE_WINDOW_MS);
      const r = streamRate(samples);
      setRate(r);
      if (r !== null && n % RATE_EVERY_TICKS === 0) setRates((h) => [...h, r].slice(-RATE_SAMPLES));
    }),
  );

  // The chips' words: the chat's model and level, else the start screen's catalog default (web/model-label.ts).
  const caps = () => app.chat()?.capabilities ?? app.harness()?.capabilities;
  const words = () => app.chips();


  return (
    <box flexDirection="column" flexShrink={0} marginLeft={2} marginRight={2}>
      <Show when={menu().length > 0}>
        <box flexDirection="column" width={p.column} alignSelf="center" border borderStyle="rounded" borderColor={t().border} backgroundColor={t().surface} paddingLeft={1} paddingRight={1}>
          <Show when={kind() !== "slash"}>
            <text fg={kind() === "skill" ? t().thinking : t().accent}>
              <b>{kind() === "skill" ? "Skills" : "Saved prompts"}</b>
            </text>
          </Show>
          <For each={menu()}>
            {(c, i) => (
              <box flexDirection="row" backgroundColor={i() === menuIndex() ? t().selection : undefined} onMouseDown={() => complete(c)}>
                <text flexShrink={0} fg={i() === menuIndex() ? t().text : kind() === "skill" ? t().thinking : kind() === "prompt" ? t().accent : t().text2}>
                  {menuName(c)}
                  <span style={{ fg: t().muted }}>{c.hint ? ` ${c.hint}` : ""}</span>
                </text>
                <text flexGrow={1} fg={t().muted} wrapMode="none" truncate>
                  {c.description ? `  ${c.description}` : ""}
                </text>
                <text flexShrink={0} fg={t().muted}>{` ${c.source}`}</text>
              </box>
            )}
          </For>
          <text fg={t().muted}>
            {kind() === "prompt" ? "↑↓ move · Tab or Enter insert · Esc close" : "↑↓ move · Tab complete · Esc close"}
            <Show when={kind() === "slash" && (commands() ?? []).some(isSkill) && !(slash() ?? "").startsWith("skill")}>
              <span style={{ fg: t().thinking }}>{`  · ${(commands() ?? []).filter(isSkill).length} skills under $`}</span>
            </Show>
          </text>
        </box>
      </Show>
      <Show when={images().length > 0}>
        <box flexDirection="row" flexWrap="wrap" paddingLeft={1} width={p.column} alignSelf="center">
          <For each={images()}>
            {(image, i) => (
              <box flexDirection="column" marginRight={2}>
                <Show when={app.imageMode}>{(protocol) => <image source={image.bytes} fit="fit" protocol={protocol()} width={10} height={4} />}</Show>
                <box flexDirection="row">
                  <text fg={t().muted}>
                    <span style={{ fg: t().text2, bg: t().surface2 }}>{` ▣ #${i() + 1} `}</span>
                    {` ${image.mimeType.replace("image/", "")} ${byteSize(image.bytes.byteLength)} `}
                  </text>
                  <text fg={t().danger} onMouseDown={() => setImages((list) => list.filter((x) => x !== image))}>
                    ×
                  </text>
                </box>
              </box>
            )}
          </For>
        </box>
      </Show>
      <Show when={fileMenu().length > 0}>
        <box flexDirection="column" width={p.column} alignSelf="center" border borderStyle="rounded" borderColor={t().border} backgroundColor={t().surface} paddingLeft={1} paddingRight={1}>
          <For each={fileMenu()}>
            {(file, i) => {
              const cut = file.lastIndexOf("/") + 1;
              return (
                <box flexDirection="row" backgroundColor={i() === fileIndex() ? t().selection : undefined} onMouseDown={() => pickFile(file)}>
                  <text wrapMode="none" truncate fg={t().muted}>
                    {"@"}
                    {file.slice(0, cut)}
                    <span style={{ fg: i() === fileIndex() ? t().text : t().text2 }}>{file.slice(cut)}</span>
                  </text>
                </box>
              );
            }}
          </For>
          <text fg={t().muted}>↑↓ move · Tab or Enter insert · Esc close</text>
        </box>
      </Show>
      <Show when={(app.chat()?.items.length ?? 0) > 0}>
        <box width={p.column} alignSelf="center">
          <JobsStrip items={app.chat()?.items ?? []} />
        </box>
      </Show>
      <Show when={p.card} keyed fallback={
        <>
          <box
            width={p.column}
            alignSelf="center"
            border
            borderStyle="rounded"
            flexDirection="row"
            borderColor={p.focused ? accentOf(t(), app.harness()?.accent) : t().border}
            backgroundColor={app.glass() ? undefined : t().surface}
            paddingLeft={1}
            paddingRight={1}
          >
            <textarea
              ref={(el: TextareaRenderable) => {
                area = el;
                p.ref(el);
              }}
              focused={p.focused}
              flexGrow={1}
              placeholder={placeholder()}
              placeholderColor={t().muted}
              textColor={t().text}
              focusedTextColor={t().text}
              backgroundColor={app.glass() ? undefined : t().surface}
              focusedBackgroundColor={app.glass() ? undefined : t().surface}
              cursorColor={t().accent}
              wrapMode="word"
              minHeight={1}
              maxHeight={8}
              keyBindings={[
                { name: "return", action: "submit" },
                { name: "kpenter", action: "submit" },
                { name: "return", shift: true, action: "newline" },
                { name: "return", meta: true, action: "newline" },
                { name: "linefeed", action: "newline" },
              ]}
              onSubmit={() => void submit()}
              onContentChange={() => setText(area?.plainText ?? "")}
            />
            <box flexShrink={0} marginLeft={1} onMouseDown={() => void submit()}>
              {/* The web composer's send is an up-arrow in a round button, dim while there is nothing to send. */}
              <text fg={text().trim() ? t().accent : t().muted}><b>{` ↑ `}</b></text>
            </box>
            <Show when={ghost()}>
              {(rest) => (
                <box position="absolute" top={0} left={1 + text().length}>
                  <text fg={t().muted}>{rest()}</text>
                </box>
              )}
            </Show>
          </box>
        </>
      }>
        {(card) => card()}
      </Show>
      <box flexDirection="row" paddingLeft={1} paddingRight={1}>
        <box flexDirection="row" flexGrow={1} overflow="hidden">
          <Show when={p.status.mode}>
            {(mode) => <text flexShrink={0} wrapMode="none" fg={mode() === "normal" ? t().accent : t().muted}><b>{mode() === "normal" ? "-- NORMAL -- " : "-- INSERT -- "}</b></text>}
          </Show>
          <Show when={p.status.leader}>
            <text flexShrink={0} wrapMode="none" fg={t().accent}><b>{`${p.status.leader} … `}</b></text>
          </Show>
          <Show when={app.conn() !== "connected" && app.conn() !== "idle"}>
            <text flexShrink={0} wrapMode="none" fg={t().warn}>{"◌ reconnecting  "}</text>
          </Show>
          {/* Chips are fills, as the web's pills are: a one-row box with side borders drew bare pipes. */}
          <box flexShrink={0} backgroundColor={app.glass() ? undefined : mix(t().surface, accentOf(t(), app.harness()?.accent), 0.18)} onMouseDown={() => p.onPick("harness")}>
            <text fg={accentOf(t(), app.harness()?.accent)}>{` ${harnessGlyph(app.harness()?.id ?? "")} ${harnessWord()}▾ `}</text>
          </box>
          <Show when={caps()?.supportsModelSelection}>
            <box flexShrink={1} backgroundColor={app.glass() ? undefined : t().surface2} marginLeft={1} onMouseDown={() => p.onPick("models")}>
              <text fg={t().text2} wrapMode="none" truncate>{` ${words().name} ▾ `}</text>
            </box>
          </Show>
          <Show when={caps()?.supportsThinkingLevel ? words().level : null}>
            {(level) => (
              <box flexShrink={0} backgroundColor={app.glass() ? undefined : t().surface2} marginLeft={1} onMouseDown={() => p.onPick("thinking")}>
                <text fg={t().muted}>{` ${thinkWord()}${levelTitle(level())} ▾ `}</text>
              </box>
            )}
          </Show>
          {/* The web's permission pill: the mode in force, a mode that asks nothing marked. Only a harness that has modes shows it. */}
          <Show when={caps()?.supportsPermissionMode ? app.chat()?.config.permissionModes?.find((m) => m.id === app.chat()?.config.permissionMode) : undefined}>
            {(mode) => (
              <box flexShrink={0} backgroundColor={app.glass() ? undefined : t().surface2} marginLeft={1} onMouseDown={() => p.onPick("permission")}>
                <text fg={mode().caution ? t().warn : t().muted}>{` ${permissionLabel() ?? mode().label} ▾ `}</text>
              </box>
            )}
          </Show>
          <Show when={app.editing() !== null}>
            <text flexShrink={0} wrapMode="none" fg={t().accent}>
              {`  ${icon("pencil")} editing message ${app.editing()?.through ?? ""} · Enter replace · Esc cancel`}
            </text>
          </Show>
          <Show when={p.status.note}>
            {(note) => (
              // A narrow footer cuts the hint before the model's name.
              <text flexShrink={100} wrapMode="none" truncate fg={t().warn}>
                {`  ${note()}`}
              </text>
            )}
          </Show>
        </box>
        <Show when={queued() > 0}>
          <text flexShrink={0} fg={t().accent} onMouseDown={() => p.onPick("queue")}>{`  +${queued()} queued`}</text>
        </Show>
        {/* One line always: the rank-dropping above sheds segments until the rest fits, and this clips rather than wraps. */}
        <text flexShrink={0} wrapMode="none" truncate onMouseDown={() => app.git() ? p.onGit() : p.onContext()}>
          {"  "}
          <Show when={kept().has("tokens") && tokensText()}>
            <span style={{ fg: t().muted }}>{tokensText()}</span>
          </Show>
          <Show when={app.git()}>
            {(g) => (
              <>
                <Show when={kept().has("git")}>
                  <span style={{ fg: t().accent, bg: t().surface }}>{` ⑂ ${g().branch ?? `detached ${g().head ?? ""}`} `}</span>
                  <Show when={g().upstream && (g().ahead > 0 || g().behind > 0)}>
                    <span style={{ fg: t().muted }}>{`${g().ahead > 0 ? ` ↑${g().ahead}` : ""}${g().behind > 0 ? ` ↓${g().behind}` : ""}`}</span>
                  </Show>
                </Show>
                <Show when={kept().has("counts")}>
                  <Show when={g().added + g().removed > 0}>
                    <span style={{ fg: t().ok }}>{` +${g().added}`}</span>
                    <span style={{ fg: t().danger }}>{` −${g().removed}`}</span>
                  </Show>
                  <span style={{ fg: g().counts.conflicts > 0 ? t().danger : g().files.length === 0 ? t().muted : t().text2 }}>{` ${gitWord(g())}  `}</span>
                </Show>
              </>
            )}
          </Show>
          {/* Gone the moment the run ends, not at the next sample. */}
          <Show when={kept().has("rate") && rateText()}>
            <span style={{ fg: t().muted }}>{`~${Math.round(rate() ?? 0)} tok/s `}</span>
            <Show when={rates().length > 1}>
              <span style={{ fg: t().text2 }}>{`${sparkline(rates())}  `}</span>
            </Show>
          </Show>
          <Show when={kept().has("spend") && spendText()}>
            <span style={{ fg: t().muted }}>{spendText()}</span>
          </Show>
          <Show when={kept().has("offer") && offer()}>
            <span style={{ fg: compactFirst() ? t().warn : t().muted }}>{offerText()}</span>
          </Show>
          <Show
            when={app.chat()?.status === "compacting"}
            fallback={
              <>
                {/* The last dozen samples: enough to see the trend without taking the hint's room. */}
                <Show when={kept().has("spark") && sparkText()}>
                  <span style={{ fg: tone() }}>{sparkText()}</span>
                </Show>
                <Show when={kept().has("win") && winText()}>
                  <span style={{ fg: tone() }}>{winText()}</span>
                </Show>
                <Show when={percent() !== null}>
                  <span style={{ fg: tone() }}>{ctxText()}</span>
                </Show>
              </>
            }
          >
            <Shimmer text="compacting " />
            <CompactSweep />
          </Show>
        </text>
      </box>
    </box>
  );
}
