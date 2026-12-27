// The start screen: what the main pane shows while no chat is open — the
// question, the box, and the choices that matter (agent, model, folder) right
// under it. Sending creates the chat and posts the message to it; nothing
// starts until the user presses Send. It reads like the hero of a just-made
// chat (hero.css, Composer's card), and the box and button carry the real
// composer's names ("Message", "Send") so every shortcut and test finds them.
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { IMAGE_MIME_TYPES, MAX_IMAGES, type HarnessStatus, type ModelInfo } from "../../shared/protocol.js";
import { insertVoice } from "../voice.js";
import { DictateButton, useDictation, type DictationProps } from "./Dictation.js";
import { VoiceIsland } from "./StatusIsland.js";
import type { AgentInfo, PermissionModeInfo } from "../../shared/protocol.js";
import { useAddImagesToDraft } from "../draft-bus.js";
import { useDismiss, useLeave } from "../hooks.js";
import { useFocusPulse } from "../composer-pulse.js";
import { useMorph } from "../hooks.js";
import { flightOf, handoff, handheld, land, pending, type Box } from "../morph.js";
import { fluidEffectsOn } from "../capillary.js";
import { boxOf } from "../measure.js";
import { usePopupMorph } from "../model-morph.js";
import { IconArrowUp, IconChevronDown, IconFolder, IconImage, IconLink, IconPlus, IconX, Spinner } from "../icons.js";
import { dataUrl, imageFiles, prepareImage, type PendingImage } from "../images.js";
import { projectScoped } from "../harness-policy.js";
import { recentForChip, startAction, startExamples, startHeading, startSendBlocked, startSetup, type StartSetup } from "../start-screen.js";
import { HeroGrid } from "./HeroGrid.js";
import { HarnessMenu } from "./HarnessMenu.js";
import { ModelPicker } from "./ModelPicker.js";
import { AgentPicker } from "./AgentPicker.js";
import { PermissionPicker } from "./PermissionPicker.js";
import { ThinkingPicker } from "./ThinkingPicker.js";
import { harnessColor } from "../harness-colors.js";

const MORPH_PARTS = [".composer-images", ".composer-bar", ".composer-input", ".composer-attach", ".composer-actions"] as const;
export function StartScreen({
  harnesses,
  harnessId,
  onHarness,
  models,
  model,
  defaultModel = null,
  thinkingLevels = [],
  thinking = "",
  onThinking,
  agents = [],
  agent = null,
  onAgent,
  onModel,
  onRefreshModels,
  workspace,
  permissionModes = [],
  permission = null,
  onPermission,
  recent,
  onPickFolder,
  onOpenRecent,
  onShowSessions,
  autoFocus,
  focusKey = 0,
  maxChars,
  voiceMode,
  voiceShortcutBlocked = false,
  onVoiceError,
  busy,
  onSend,
  onDraft,
  initialText = "",
  initialImages,
  initialLinkedHidden = null,
  landing = null,
}: {
  harnesses: HarnessStatus[];
  harnessId: string | null;
  onHarness: (id: string) => void;
  /** The permission modes a fresh chat could start in (Claude Code, Codex); none draws no chip. */
  permissionModes?: PermissionModeInfo[];
  /** The mode in force for the chat to be: a pick, else the harness's own default. */
  permission?: string | null;
  onPermission?: (mode: string) => void;
  /** The harness's models for this folder, read before any chat exists. */
  models: ModelInfo[];
  /** Visible primary roles for a harness that exposes them before a chat exists. */
  agents?: AgentInfo[];
  /** An explicit primary-role pick, null to leave the provider's default alone. */
  agent?: string | null;
  /** The model picked here, or null to start on the harness's own default. */
  model: string | null;
  /** The harness's own default for a fresh chat, when it says one; named on the chip when nothing is picked. */
  defaultModel?: { model: string; thinkingLevel: string | null } | null;
  /** The thinking levels the harness offers a fresh chat; a footer on the model chip when any. */
  thinkingLevels?: string[];
  /** The level picked here, "" for the harness's default. */
  thinking?: string;
  onThinking?: (level: string) => void;
  onModel: (key: string) => void;
  onRefreshModels: () => Promise<void>;
  onAgent?: (id: string | null) => void;
  workspace: { name: string; path: string } | null;
  /** Recent folder paths, newest first (the chip's menu, plus "Choose another folder…"). */
  recent: string[];
  onPickFolder: () => void;
  onOpenRecent: (path: string) => void;
  /** Phones only: the drawer of open sessions from the screen itself. */
  onShowSessions?: () => void;
  autoFocus: boolean;
  /** A change puts the focus back in the box (a folder was just picked). */
  focusKey?: number;
  maxChars: number;
  /** A send is in flight: the box is read-only and Send shows it. */
  busy: boolean;
  /** What a share or prompt link brought: the text (and its note) and images already in the box. */
  initialText?: string;
  initialImages?: PendingImage[];
  initialLinkedHidden?: number | null;
  /**
   * The words and images this screen just sent, while its chat waits for its first prompt to draw: the screen
   * stays up, read-only, showing them, and leaves its box and words behind for the chat to glide from (morph.ts).
   */
  landing?: { text: string; images: PendingImage[] } | null;
  /** The draft and the attached images (a share). Return true once the chat took them. */
  onSend: (text: string, images: PendingImage[]) => Promise<boolean>;
  /** What the box holds now, each time it changes: the app keeps it for the tab, since this screen unmounts when another tab is shown. */
  onDraft?: (text: string, images: PendingImage[]) => void;
} & DictationProps) {
  const [draft, setText] = useState(initialText);
  const [attached, setImages] = useState<PendingImage[]>(initialImages ?? []);
  /** Bumped by a send: every chip menu on this screen closes on it (the model, the agent, the harness). */
  const [dismiss, setDismiss] = useState(0);
  // Once sent, the screen shows what it sent however its own state is cleared meanwhile.
  const text = landing ? landing.text : draft;
  const images = landing ? landing.images : attached;
  // Tell the app what the box holds, so a tab switch can put it back (not while the sent words are only on show).
  const onDraftRef = useRef(onDraft);
  onDraftRef.current = onDraft;
  useEffect(() => {
    if (!landing) onDraftRef.current?.(draft, attached);
  }, [draft, attached, landing]);
  const [linkedHidden, setLinkedHidden] = useState<number | null>(initialLinkedHidden);
  const [imageError, setImageError] = useState<string | null>(null);
  const blind = images.length > 0 && models.find((entry) => entry.key === (model ?? defaultModel?.model))?.vision === false;
  const imageHint = "Sent as a file: this model can't see images";
  const [dragging, setDragging] = useState(false);
  const area = useRef<HTMLTextAreaElement>(null);
  const voiceCaret = useRef<number | null>(null);
  const voice = useDictation(busy || landing ? undefined : voiceMode, voiceShortcutBlocked, (transcript) => {
    const input = area.current;
    if (!input) return;
    const joined = insertVoice(draft, input.selectionEnd, transcript);
    voiceCaret.current = joined.caret;
    setText(joined.text);
    input.focus();
  }, onVoiceError);
  useLayoutEffect(() => {
    if (voiceCaret.current === null) return;
    area.current?.setSelectionRange(voiceCaret.current, voiceCaret.current);
    voiceCaret.current = null;
  }, [draft]);
  const card = useRef<HTMLDivElement>(null);
  // The focus pulse (composer-pulse.ts), shared with the chat composer: the screen's autofocus
  // box pulses like the chat's does, and Rune's start card does at boot.
  const { pulsing, onFocus: pulseOnFocus, onBlur: pulseOnBlur } = useFocusPulse(card);
  const filePicker = useRef<HTMLInputElement>(null);
  const setup = (): StartSetup => startSetup(harnesses, harnessId, workspace?.name ?? null, text, images.length, busy);
  const heading = startHeading(setup());
  const blocked = startSendBlocked(setup());
  const name = harnesses.find((h) => h.id === harnessId)?.displayName ?? "the agent";
  // The screen draws the harness's declared containment, not its name: a read-only
  // surface gets the "never edits" copy, a projectless one hides the folder chip.
  const readOnly = harnesses.find((h) => h.id === harnessId)?.capabilities.readOnlyHarness === true;
  const projectless = !projectScoped(harnesses, harnessId ?? "");
  // The model chip is the composer's, before a chat exists: only a harness that can change models
  // has one, and only once its list has loaded (the fetch runs when the harness or folder changes).
  // The chosen model's own levels when it lists them (omp's per-model efforts), else the harness's.
  const levelsOf = (key: string | null | undefined) => {
    const own = models.find((m) => m.key === key)?.levels;
    return own?.length ? own : thinkingLevels;
  };
  const levels = levelsOf(model ?? defaultModel?.model);
  const showModel = harnesses.find((h) => h.id === harnessId)?.capabilities.supportsModelSelection === true && models.length > 0;
  const tooLong = text.length > maxChars;
  const showAgents = harnesses.some((h) => h.id === harnessId && h.capabilities.supportsAgentSelection) && agents.length > 0 && onAgent !== undefined;

  // The box grows with the draft like the real composer's.
  useLayoutEffect(() => {
    const el = area.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 260)}px`;
  }, [text]);

  const glideResize = useMorph(card, `${text.length}:${images.length}`, MORPH_PARTS);
  useLayoutEffect(() => {
    const el = card.current;
    if (!el || !fluidEffectsOn()) return;
    const observer = new ResizeObserver(() => glideResize());
    observer.observe(el.parentElement!);
    return () => observer.disconnect();
  }, [glideResize]);

  // Remember where the box (and, while held, the words) are, and hand those places to the chat when the
  // screen goes: the dock glides from the hero card's box whether the send is held mid-flight or the
  // person simply goes back to an open tab. Measured on each render, not in the cleanup: by then the
  // swap has already moved things.
  const left = useRef<{ card: Box | null; words: Box | null; text: string } | null>(null);
  useLayoutEffect(() => {
    // `boxOf` takes a press give back out (measure.ts): the card can still be easing from the click that sent it,
    // and the dock must start where the box lays out, not where it happens to be painted.
    const cardBox = card.current ? boxOf(card.current) : null;
    const cardCopy = cardBox ? { left: cardBox.left, top: cardBox.top, width: cardBox.width, height: cardBox.height } : null;
    if (!landing) {
      // Mid-glide the painted box is the flight's, not the layout's (the glide animates the height too):
      // recording it would hand the next swap a box from halfway through this one. Keep the settled box.
      if (card.current && !flightOf(card.current) && !card.current.classList.contains("is-morphing")) {
        left.current = cardCopy ? { card: cardCopy, words: null, text: "" } : null;
      }
      return;
    }
    const wordBox = area.current ? boxOf(area.current) : null;
    left.current = { card: cardCopy, words: wordBox ? { left: wordBox.left, top: wordBox.top, width: wordBox.width, height: wordBox.height } : null, text: landing.text };
  });
  useLayoutEffect(
    () => () => {
      const mine = left.current;
      if (!mine) return;
      // A tab switch has already left the box as it was painted, which is nearer the eye than the settled one kept here.
      if (!pending("start-card")) handoff("start-card", mine.card);
      handoff(`start-prompt:${mine.text.trim()}`, mine.words);
    },
    [],
  );

  // The wrapper's height while the card glides in. The column is centred, so it would drift as the card's own height
  // runs; held at the landed height, the card has one place to land. React owns the class with it: a render during the
  // flight would otherwise strip the one `land` put on.
  const [held, setHeld] = useState<number | null>(null);
  useLayoutEffect(() => {
    const el = card.current;
    if (landing || !el || handheld() || !pending("start-card") || !fluidEffectsOn()) return;
    const height = el.parentElement!.offsetHeight;
    // A new tab is the same card at another place, not a blank composer: it takes the previous dock's spring in reverse.
    const run = land("start-card", el, { height: true, anchor: "bottom", spring: true, while: "is-landing" });
    if (!run) return;
    setHeld(height);
    const landed = () => setHeld(null);
    run.finished.then(landed, landed);
  }, []);
  // Focus once on desktop (a phone would open the keyboard at it).
  useEffect(() => {
    if (autoFocus) area.current?.focus();
  }, [autoFocus, focusKey]);

  // Images go in as in the real composer: pasted, dropped, picked, or sent here from elsewhere in the app.
  const addImages = async (files: File[]) => {
    if (files.length === 0) return;
    setImageError(null);
    const room = MAX_IMAGES - images.length;
    if (room <= 0) {
      setImageError(`Up to ${MAX_IMAGES} images per message`);
      return;
    }
    const added: PendingImage[] = [];
    for (const file of files.slice(0, room)) {
      try {
        added.push(await prepareImage(file));
      } catch (error) {
        setImageError(error instanceof Error ? error.message : String(error));
      }
    }
    if (files.length > room) setImageError(`Up to ${MAX_IMAGES} images per message`);
    setImages((current) => [...current, ...added].slice(0, MAX_IMAGES));
    area.current?.focus();
  };
  useAddImagesToDraft((files) => void addImages(files));
  const hasFiles = (e: React.DragEvent) => e.dataTransfer.types.includes("Files");

  /** Leave this screen's places behind for the chat (morph.ts): its dock and its first bubble claim them. */
  const leaveFor = (sent: string) => {
    const cardBox = card.current ? boxOf(card.current) : null;
    const wordBox = area.current ? boxOf(area.current) : null;
    const box = (rect: DOMRect | null) => (rect ? { left: rect.left, top: rect.top, width: rect.width, height: rect.height } : null);
    handoff("start-card", box(cardBox));
    handoff(`start-prompt:${sent.trim()}`, box(wordBox));
  };

  const submit = async () => {
    // The held picture still has the sent words, and `inert` lets go of the focus only at the next frame: an Enter
    // in between would send them again, as a second chat.
    if (busy || landing || voice.view) return;
    const action = startAction(setup());
    if (action.kind === "pick-folder") {
      onPickFolder();
      return;
    }
    if (action.kind === "blocked") return;
    // Images go with the first message; the chat keeps them as its attachments.
    const sent = text;
    // A chip's open menu closes before the swap, not with it: it would otherwise hang over the glide as a fading
    // list. Each picker closes on this count, so the send dismisses the menu it owns instead of pressing Escape at
    // the document and hoping the right one hears it.
    setDismiss((n) => n + 1);
    // The box and the words are handed over now, not only when this screen goes: a harness that echoes the prompt
    // before the first paint after it never shows the held screen, and the dock still has to fly from here.
    leaveFor(sent);
    const ok = await onSend(text.trim(), images);
    if (ok) {
      setText("");
      setImages([]);
      setImageError(null);
      setLinkedHidden(null);
    } else {
      // The send was refused: nothing claims these, so they are dropped rather than left for a later mount.
      handoff("start-card", null);
      handoff(`start-prompt:${sent.trim()}`, null);
    }
  };

  // Enter sends on a keyboard; on touch it adds a line (the Send button sends), as in the real composer.
  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key !== "Enter" || e.shiftKey || e.nativeEvent.isComposing || window.matchMedia("(pointer: coarse)").matches) return;
    e.preventDefault();
    void submit();
  };

  return (
    // Held, it is only a picture of what was sent: inert, so no second "Message" box takes focus or a click.
    <div className={`hero start-screen${landing ? " is-leaving" : ""}`} style={harnessColor(harnessId ?? undefined)} inert={landing ? true : undefined}>
      <div className="hero-inner">
        <span className="hero-mark" aria-hidden="true">
          {/* The mark: an outlined prompt chevron with its cursor, drawn on the dot grid behind it. One
              hairline sheen inside the chevron's upper arm is the only fill, so it reads as a lit edge
              rather than a flat glyph. Nothing here is traced from a reference. */}
          <span className="hero-mark-grid">
            <HeroGrid />
          </span>
          <svg viewBox="0 0 56 56" width="56" height="56" fill="none">
            <path d="M16 16 29 28 16 40" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round" />
            <path d="M34 40h6" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" />
            <path d="M19 19.3 26.1 25.9" stroke="var(--accent-fg)" strokeWidth="1.2" strokeLinecap="round" opacity="0.45" />
          </svg>
        </span>
        <h2 className="hero-title">
          {heading.project ? (
            <>
              {heading.before}
              <span className="hero-project"><IconFolder size={32} className="hero-project-icon" />{heading.project}</span>
              {heading.after}
            </>
          ) : (
            heading.title
          )}
        </h2>
        <p className="hero-sub muted">
          {readOnly ? "It reads, searches, and computes — it never edits your files." : workspace ? "It runs with its normal tools, as you, in this folder." : "Choose the folder it should work in."}
        </p>
        <ul className="hero-examples" aria-label="Example prompts">
          {startExamples(harnessId).map((example) => (
            <li key={example}>
              <button
                type="button"
                className="hero-example"
                onClick={() => {
                  setText(example);
                  area.current?.focus();
                }}
              >
                {example}
              </button>
            </li>
          ))}
        </ul>
        <div className={`composer is-hero${held !== null ? " is-held" : ""}`} style={held !== null ? { height: held } : undefined}>
          <VoiceIsland voice={voice} />
          <div
            ref={card}
            className={`composer-card${dragging ? " is-dragging" : ""}${pulsing ? " is-pulsing" : ""}${held !== null ? " is-landing" : ""}`}
            onFocus={pulseOnFocus}
            onBlur={pulseOnBlur}
            onDragOver={(e) => {
              if (busy || !hasFiles(e)) return;
              e.preventDefault();
              setDragging(true);
            }}
            onDragLeave={(e) => {
              if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDragging(false);
            }}
            onDrop={(e) => {
              if (busy || !hasFiles(e)) return;
              e.preventDefault();
              setDragging(false);
              void addImages(imageFiles(e.dataTransfer.files));
            }}
          >
            {dragging ? (
              <div className="composer-drop" aria-hidden="true">
                Drop images to attach them
              </div>
            ) : null}
            {imageError || blind ? (
              <p className="composer-note" role="status">
                {imageError ?? imageHint}
              </p>
            ) : null}
            {linkedHidden !== null ? (
              <p className="composer-note composer-linked" role="status">
                <IconLink size={13} />
                <span>
                  From a link: read it before you send it.
                  {linkedHidden > 0 ? ` ${linkedHidden} hidden character${linkedHidden === 1 ? " was" : "s were"} taken out.` : ""}
                </span>
                <button type="button" className="icon-btn" aria-label="Dismiss the link note" onClick={() => setLinkedHidden(null)}>
                  <IconX size={11} />
                </button>
              </p>
            ) : null}
            <textarea
              ref={area}
              className="composer-input"
              rows={2}
              value={text}
              // Startup only gates a second send. A slow harness must not take away the draft box:
              // only the final morph is a held picture of the words already sent.
              readOnly={landing !== null}
              placeholder={`Ask ${name} to…`}
              aria-label="Message"
              onChange={(e) => setText(e.target.value)}
              onKeyDown={onKeyDown}
              onPaste={(e) => {
                // Spreadsheets and rich editors copy a rendering beside the text; paste the text then.
                const files = imageFiles(e.clipboardData.files);
                if (files.length === 0 || e.clipboardData.getData("text/plain")) return;
                e.preventDefault();
                void addImages(files);
              }}
              enterKeyHint="send"
            />
            {/* The chat composer's order: the prompt, its attachments, then the controls.
                Above the textarea they displace its text, not the controls below them. */}
            {images.length > 0 ? (
              <ul className="composer-images" aria-label="Attached images">
                {images.map((image, i) => (
                  <li key={image.id} className="composer-image" title={blind ? imageHint : undefined}>
                    <img src={dataUrl(image)} alt={`Attached image #${i + 1}`} />
                    <button type="button" className="composer-image-remove" aria-label={`Remove image #${i + 1}`} onClick={() => setImages((list) => list.filter((_, j) => j !== i))}>
                      <IconX size={11} />
                    </button>
                  </li>
                ))}
              </ul>
            ) : null}
            <div className="composer-bar">
              <div className="composer-controls" data-harness-accent={harnesses.find((h) => h.id === harnessId)?.accent}>
                <button
                  type="button"
                  className="icon-btn composer-attach"
                  aria-label="Attach images"
                  title="Attach images (or paste / drop them)"
                  disabled={busy || images.length >= MAX_IMAGES}
                  onClick={() => filePicker.current?.click()}
                >
                  <IconImage size={16} className="attach-image" />
                  <IconPlus size={16} className="attach-plus" />
                </button>
                <DictateButton voice={voice} />
                <input
                  ref={filePicker}
                  type="file"
                  accept={IMAGE_MIME_TYPES.join(",")}
                  multiple
                  hidden
                  onChange={(e) => {
                    void addImages(imageFiles(e.target.files));
                    e.target.value = "";
                  }}
                />
                {/* The same split pill a chat's composer draws: the harness mark, then the model (and
                    its level) as one sentence. The folder stays its own chip: it is a different kind
                    of choice. */}
                {showAgents ? <AgentPicker agents={agents} current={agent} viewportSheet={window.matchMedia("(max-width: 819px)").matches} disabled={busy} onSelect={(id) => onAgent?.(id)} onDefault={() => onAgent?.(null)} dismiss={dismiss} /> : null}
                <div className="composer-pill">
                  <HarnessMenu
                    variant="chip"
                    label="Agent for this chat"
                    menuLabel="Agent"
                    currentId={harnessId}
                    choices={harnesses.map((h) => ({ harness: h, blocked: h.available ? null : (h.reason ?? "Not available") }))}
                    onPick={onHarness}
                    ariaKeyShortcuts="Enter"
                    dismiss={dismiss}
                  />
                  {showModel && harnessId ? (
                    <div className="composer-pill-settings">
                      <ModelPicker
                        models={models}
                        current={model}
                        // The level has its own picker beside this one, so the model's chip names the model alone.
                        defaultModel={defaultModel ? { ...defaultModel, thinkingLevel: null } : defaultModel}
                        harnessId={harnessId}
                        disabled={busy}
                        onSelect={(key) => {
                          onModel(key);
                          // A level the new model does not take would be refused when the chat starts: back to its default.
                          if (thinking && !levelsOf(key).includes(thinking)) onThinking?.("");
                        }}
                        onRefresh={onRefreshModels}
                        emptyLabel="Default model"
                        dismiss={dismiss}
                      />
                      {onThinking && levels.length > 0 ? (
                        <ThinkingPicker
                          levels={levels}
                          current={thinking ?? ""}
                          sent={null}
                          defaultLevel="Model default"
                          inherited={model ? null : defaultModel?.thinkingLevel}
                          disabled={busy}
                          onSelect={onThinking}
                        />
                      ) : null}
                    </div>
                  ) : null}
                </div>
                {permissionModes.length > 0 ? (
                  <div className="composer-policy">
                    <PermissionPicker modes={permissionModes} current={permission} disabled={busy} onSelect={(mode) => onPermission?.(mode)} />
                  </div>
                ) : null}
                {!projectless ? <FolderChip workspace={workspace} recent={recent} onPick={onPickFolder} onOpen={onOpenRecent} /> : null}
              </div>
              <div className="composer-actions">
                {tooLong ? (
                  <span className="composer-error">
                    {text.length.toLocaleString()} / {maxChars.toLocaleString()}
                  </span>
                ) : null}
                <button
                  type="button"
                  className="round-btn"
                  aria-label="Send"
                  title={blocked ?? undefined}
                  disabled={blocked !== null || tooLong || voice.view !== null}
                  onClick={() => void submit()}
                >
                  {busy ? <Spinner size={16} /> : <IconArrowUp size={16} />}
                </button>
              </div>
            </div>
          </div>
        </div>
        {onShowSessions ? (
          <button type="button" className="btn btn-ghost drawer-open-inline start-sessions" onClick={onShowSessions}>
            Show sessions
          </button>
        ) : null}
      </div>
    </div>
  );
}

/**
 * The folder chip: its menu lists the recent folders, then "Choose another
 * folder…" for the browser. With no folder chosen it stands out (accent
 * outline) so the one missing choice is obvious.
 */
function FolderChip({ workspace, recent, onPick, onOpen }: { workspace: { name: string; path: string } | null; recent: string[]; onPick: () => void; onOpen: (path: string) => void }) {
  const [open, setOpen] = useState(false);
  const { render: showMenu, leaving } = useLeave(open);
  const wrap = useRef<HTMLDivElement>(null);
  const menu = useRef<HTMLUListElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  useDismiss(wrap, open, () => setOpen(false));
  // The same placement and glide as the agent, model and permission menus beside it.
  usePopupMorph(trigger, menu, showMenu, leaving, true);
  const items = recentForChip(recent, workspace?.path ?? null);
  const pick = (run: () => void) => {
    setOpen(false);
    run();
  };
  const onKey = (e: KeyboardEvent<HTMLElement>) => {
    if (e.key === "Escape") {
      setOpen(false);
      return;
    }
    const buttons = menu.current?.querySelectorAll<HTMLButtonElement>("button");
    if (!buttons?.length) return;
    const index = [...buttons].findIndex((b) => b === document.activeElement);
    if (e.key === "ArrowDown") {
      e.preventDefault();
      (buttons[(index + 1) % buttons.length] as HTMLButtonElement).focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      (buttons[(index - 1 + buttons.length) % buttons.length] as HTMLButtonElement).focus();
    }
  };
  useEffect(() => {
    if (open) menu.current?.querySelector("button")?.focus();
  }, [open]);
  const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;
  return (
    <div className="folder-chip-wrap" ref={wrap}>
      <button
        ref={trigger}
        type="button"
        className={`folder-chip${workspace ? "" : " is-needed"}`}
        aria-label={`Folder: ${workspace?.name ?? "none chosen"}`}
        aria-haspopup="menu"
        aria-expanded={open}
        title={workspace?.path}
        onClick={() => setOpen((v) => !v)}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") {
            e.preventDefault();
            setOpen(true);
          }
        }}
      >
        <IconFolder size={14} />
        <span className="folder-chip-name">{workspace?.name ?? "Choose a folder"}</span>
        <IconChevronDown size={12} />
      </button>
      {showMenu ? (
        <>
          <div className="menu-backdrop" onClick={() => setOpen(false)} aria-hidden="true" />
          <ul ref={menu} className={`menu-list folder-menu${leaving ? " is-leaving" : ""}`} role="menu" aria-label="Folder" onKeyDown={onKey}>
            {items.map((path, _index) => (
              <li key={path} role="none">
                <button type="button" role="menuitem" title={path} onClick={() => pick(() => onOpen(path))}>
                  <IconFolder size={13} />
                  <span className="folder-menu-name">{folderName(path)}</span>
                  <span className="folder-menu-path muted">{path}</span>
                </button>
              </li>
            ))}
            <li role="none" className="folder-menu-other">
              <button type="button" role="menuitem" onClick={() => pick(onPick)}>
                Choose another folder…
              </button>
            </li>
          </ul>
        </>
      ) : null}
    </div>
  );
}
