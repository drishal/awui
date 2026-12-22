// The status island: one surface above the prompt that says the thing that matters most, widens for a moment when
// something changes, and opens upward into the sections the status stack used to keep on show (after the phone's
// Dynamic Island). What it says and when it peeks is island.ts; the sections themselves are StatusStack.tsx's.
//
// The pill is one button for its whole life. Opening grows the surface around it, so the thing just pressed stays under
// the pointer and keeps the focus, and pressing it again closes. The surface's box runs on springs that keep their
// velocity when they are sent somewhere new (a CSS transition starts again from rest, which reads as a stutter when a
// peek is interrupted). Its width and height are really changed, not scaled, so the words and corners never stretch;
// that costs a layout of this one box, which `contain` keeps from reaching the page. The row it stands in never
// changes height, so nothing it does moves the transcript.
import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { stepSpring, type SpringState } from "../effort-spring.js";
import { useDismiss, useLeave } from "../hooks.js";
import { IconAlertCircle, IconBranch, IconCheck, IconChevronDown, IconFile, IconQueue, IconTerminal, Spinner } from "../icons.js";
import { COALESCE_MS, islandBubble, islandEvent, islandNotes, NO_PEEK, peekAt, SECTION_LABEL, type IslandEvent, type IslandInput, type IslandMark, type IslandNote, type IslandSection } from "../island.js";
import { motionOff } from "../morph.js";
import { Segmented } from "./Segmented.js";

/** The widest a pill gets, and the widest the open surface does (px); both give way to a narrower composer. */
const PILL_MAX = 480;
const OPEN_MAX = 560;
/** Between the pill and the bubble beside it. */
const BUBBLE_GAP = 6;
/** How long the words that were replaced stay to fade (island.css). */
const WORDS_OUT_MS = 180;
/** Height is damped a little harder than width: a surface that bounces up and down over text is noise. */
const WIDTH = { stiffness: 300, damping: 26 };
const HEIGHT = { stiffness: 300, damping: 30 };

type Axis = "w" | "h" | "r" | "x" | "b";
/** The pill's width, the surface's height and radius, the pair's shift off centre, and how far out the bubble is (0–1). */
type Shape = Record<Axis, number>;
const AXES: readonly Axis[] = ["w", "h", "r", "x", "b"];

function Mark({ note }: { note: IslandNote }) {
  if (note.progress && note.mark === "progress") {
    const part = note.progress.total > 0 ? note.progress.done / note.progress.total : 0;
    return (
      <svg className="island-ring" viewBox="0 0 16 16" width={16} height={16} aria-hidden="true">
        <circle cx="8" cy="8" r="6" pathLength={1} />
        <circle className="is-done" cx="8" cy="8" r="6" pathLength={1} strokeDasharray="1 1" strokeDashoffset={1 - part} />
      </svg>
    );
  }
  const icons: Record<IslandMark, React.ReactNode> = {
    ask: <span className="session-asking-dot" />,
    warn: <IconAlertCircle size={14} />,
    busy: <Spinner size={13} />,
    progress: <Spinner size={13} />,
    done: <IconCheck size={14} draw />,
    failed: <IconAlertCircle size={14} />,
    queue: <IconQueue size={14} />,
    recap: <IconFile size={14} />,
    git: <IconBranch size={14} />,
    env: <IconTerminal size={14} />,
  };
  return <span className={`island-mark is-${note.mark}`} aria-hidden="true">{icons[note.mark]}</span>;
}

/** The chevron says which way a press goes; what goes somewhere else (the branch's sheet, a waiting request) has none. */
function Words({ note, git, open, leaving = false }: { note: IslandNote; git: React.ReactNode; open: boolean; leaving?: boolean }) {
  return (
    <span className={`island-words${leaving ? " is-leaving" : ""}`} aria-hidden={leaving || undefined}>
      {note.id === "git" && git ? git : (
        <>
          <Mark note={note} />
          <span className="island-label">{note.label}</span>
          {note.detail ? <span className="island-detail">{note.detail}</span> : null}
        </>
      )}
      {open || (note.id !== "git" && note.id !== "ask") ? <IconChevronDown size={12} className="fold-chevron island-chevron" /> : null}
    </span>
  );
}

export function StatusIsland({
  input,
  sections,
  git,
  onGit,
  onAsk,
  editing = false,
  left = 0,
  pillRef: pill,
}: {
  input: IslandInput;
  /** What each section draws; one that is absent has nothing in it. */
  sections: Partial<Record<IslandSection, React.ReactNode>>;
  /** The branch's own words (GitWords), for when git is all there is to say. */
  git: React.ReactNode;
  onGit: () => void;
  /** Take the person to the request that waits: its card is where it is answered. */
  onAsk: () => void;
  /** A queued message is being edited in it: Escape ends the edit, and only a press on the pill closes the island. */
  editing?: boolean;
  /** Counts the presses inside it that went somewhere else (a file, a child chat): each one closes it, so it is not in the way. */
  left?: number;
  /** The pill, for whoever needs its box (a queued prompt that runs while its row is out of sight leaves from here). */
  pillRef: React.RefObject<HTMLButtonElement | null>;
}) {
  const notes = useMemo(() => islandNotes(input), [input]);
  const [open, setOpen] = useState(false);
  const [picked, setPicked] = useState<IslandSection | null>(null);
  const [peek, setPeek] = useState<IslandEvent | null>(null);
  // The pointer on it, or a keyboard in it: nothing peeks and the pill never shrinks, so what is about to be pressed
  // does not move away.
  const [held, setHeld] = useState(false);
  const live = useRef({ held, open, input });
  live.current = { held, open, input };

  // --- what to say -------------------------------------------------------------------------------------------
  const shownPeek = open ? null : peek;
  const main = shownPeek && notes[0]?.mark !== "ask" ? shownPeek : notes[0];
  const bubble = main && !open ? islandBubble(main === shownPeek ? [main, ...notes] : notes) : null;
  const present = notes.length > 0;
  const { render, leaving } = useLeave(present);
  // The bubble goes back in behind the pill before it is gone.
  const beside = useLeave(bubble !== null);
  const lastBubble = useRef(bubble);
  if (bubble) lastBubble.current = bubble;
  const other = lastBubble.current;
  const last = useRef(main);
  if (main) last.current = main;
  const note = main ?? last.current;

  // Changes this close together are one: the baseline waits for the timer, so three jobs that end at once are three.
  const baseline = useRef(input);
  const settling = useRef<number | undefined>(undefined);
  const clock = useRef(NO_PEEK);
  const ending = useRef<number | undefined>(undefined);
  useEffect(() => {
    if (settling.current !== undefined) return;
    if (!islandEvent(baseline.current, input)) {
      baseline.current = input;
      return;
    }
    settling.current = window.setTimeout(() => {
      settling.current = undefined;
      const event = islandEvent(baseline.current, live.current.input);
      baseline.current = live.current.input;
      if (!event || live.current.open || live.current.held) return;
      const next = peekAt(clock.current, Date.now(), event.urgent);
      if (!next) return;
      clock.current = next;
      setPeek(event);
      window.clearTimeout(ending.current);
      ending.current = window.setTimeout(() => setPeek(null), next.until - Date.now());
    }, COALESCE_MS);
  }, [input]);
  useEffect(() => () => {
    window.clearTimeout(settling.current);
    settling.current = undefined;
    window.clearTimeout(ending.current);
  }, []);

  // Words that change under one id change in place; another thing to say crosses over the one it replaces.
  const [gone, setGone] = useState<IslandNote | null>(null);
  const was = useRef(note);
  useLayoutEffect(() => {
    const before = was.current;
    was.current = note;
    if (!before || !note || before.id === note.id) return;
    setGone(before);
    const timer = window.setTimeout(() => setGone(null), WORDS_OUT_MS);
    return () => window.clearTimeout(timer);
  }, [note]);

  // --- the sections ------------------------------------------------------------------------------------------
  const have = (Object.keys(SECTION_LABEL) as IslandSection[]).filter((section) => sections[section]);
  const section = picked && have.includes(picked) ? picked : note && have.includes(note.section) ? note.section : have[0];
  const body = useLeave(open && section !== undefined);
  const close = useCallback(() => setOpen(false), []);
  useEffect(() => {
    if (left > 0) setOpen(false);
  }, [left]);
  // Nothing left to open: the last section went while it was open.
  useEffect(() => {
    if (open && section === undefined) setOpen(false);
  }, [open, section]);
  const openAt = (at: IslandSection | null) => {
    setPicked(at);
    setPeek(null);
    setOpen(true);
  };
  const act = (on: IslandNote) => {
    if (on.id === "git") onGit();
    else if (on.id === "ask") onAsk();
    else openAt(on.section);
  };

  // --- the shape ---------------------------------------------------------------------------------------------
  const slot = useRef<HTMLDivElement>(null);
  const surface = useRef<HTMLDivElement>(null);
  const bubbleEl = useRef<HTMLButtonElement>(null);
  const bodyEl = useRef<HTMLDivElement>(null);
  useDismiss(surface, open && !editing, close, { escape: true, escapeFocus: () => pill.current?.focus({ preventScroll: true }) });
  const springs = useRef<Record<Axis, SpringState> | null>(null);
  const goal = useRef<Shape>({ w: 0, h: 0, r: 0, x: 0, b: 0 });
  const bubbleWidth = useRef(0);
  const frame = useRef<number | undefined>(undefined);

  const draw = useCallback(() => {
    const s = springs.current;
    const box = surface.current;
    if (!s || !box) return;
    box.style.width = `${Math.max(0, s.w.x)}px`;
    box.style.height = `${Math.max(0, s.h.x)}px`;
    box.style.borderRadius = `${Math.max(0, s.r.x)}px`;
    box.style.transform = `translateX(calc(-50% + ${s.x.x}px))`;
    const other = bubbleEl.current;
    if (!other) return;
    // It comes out from behind the pill's end and settles beside it.
    const out = Math.max(0, s.b.x);
    other.style.opacity = String(Math.min(1, out * 1.4));
    other.style.transform = `translateX(${s.x.x + s.w.x / 2 + BUBBLE_GAP * out - (1 - out) * bubbleWidth.current * 0.6}px) scale(${0.6 + 0.4 * out})`;
  }, []);

  const run = useCallback((to: Shape) => {
    goal.current = to;
    const at = springs.current;
    if (!at || motionOff() || document.hidden) {
      springs.current = Object.fromEntries(AXES.map((axis) => [axis, { x: to[axis], v: 0 }])) as Record<Axis, SpringState>;
      if (frame.current !== undefined) cancelAnimationFrame(frame.current);
      frame.current = undefined;
      surface.current?.classList.remove("is-moving");
      draw();
      return;
    }
    if (frame.current !== undefined) return;
    let before = performance.now();
    surface.current?.classList.add("is-moving");
    const step = (now: number) => {
      // A dropped frame is caught up in small steps, and a long stall is not replayed.
      const dt = Math.min(0.048, Math.max(0.001, (now - before) / 1000));
      before = now;
      const parts = Math.ceil(dt / 0.004);
      let moving = false;
      for (const axis of AXES) {
        const s = at[axis];
        const target = goal.current[axis];
        const { stiffness, damping } = axis === "h" ? HEIGHT : WIDTH;
        for (let i = 0; i < parts; i++) stepSpring(s, target, stiffness, damping, dt / parts);
        const unit = axis === "b" ? 0.004 : 0.15;
        if (Math.abs(target - s.x) > unit || Math.abs(s.v) > unit * 12) moving = true;
        else {
          s.x = target;
          s.v = 0;
        }
      }
      draw();
      frame.current = moving ? requestAnimationFrame(step) : undefined;
      if (!moving) surface.current?.classList.remove("is-moving");
    };
    frame.current = requestAnimationFrame(step);
  }, [draw]);
  useEffect(() => () => {
    if (frame.current !== undefined) cancelAnimationFrame(frame.current);
    frame.current = undefined;
  }, []);

  // One read of the page per change, never per frame: the words' own width, the bubble's, and the open body's height.
  const wasOpen = useRef(open);
  const measure = useCallback((force: boolean) => {
    const row = slot.current;
    const button = pill.current;
    if (!row || !button) return;
    const room = row.clientWidth;
    if (room === 0) return;
    const second = bubbleEl.current;
    const out = second !== null && !second.classList.contains("is-leaving");
    bubbleWidth.current = second ? second.offsetWidth : bubbleWidth.current;
    const taken = out ? bubbleWidth.current + BUBBLE_GAP : 0;
    row.style.setProperty("--island-room", `${Math.min(PILL_MAX, room - taken)}px`);
    row.style.setProperty("--island-open", `${Math.min(OPEN_MAX, room)}px`);
    const words = button.querySelector<HTMLElement>(".island-words:not(.is-leaving)");
    const tall = button.offsetHeight;
    const opened = live.current.open && bodyEl.current;
    const own = (words?.offsetWidth ?? 0) + 2;
    run({
      w: opened ? Math.min(OPEN_MAX, room) : live.current.held && !force ? Math.max(own, Math.min(goal.current.w, room - taken)) : own,
      h: opened ? tall + bodyEl.current!.offsetHeight + 2 : tall + 2,
      r: opened ? 16 : (tall + 2) / 2,
      x: opened || !out ? 0 : -taken / 2,
      b: out ? 1 : 0,
    });
  }, [run, pill]);
  const words = note ? `${note.id}|${note.label}|${note.detail ?? ""}` : "";
  useLayoutEffect(() => {
    const changed = wasOpen.current !== open;
    wasOpen.current = open;
    measure(changed || open);
  }, [measure, words, input.git, bubble?.id, bubble?.short, beside.render, open, section, held, body.render, render]);
  useEffect(() => {
    const row = slot.current;
    if (!row || typeof ResizeObserver === "undefined") return;
    // The composer's width, and rows that come and go while the island is open.
    const observer = new ResizeObserver(() => measure(live.current.open));
    observer.observe(row);
    if (bodyEl.current) observer.observe(bodyEl.current);
    const said = row.querySelector(".island-words:not(.is-leaving)");
    if (said) observer.observe(said);
    return () => observer.disconnect();
  }, [measure, body.render, render, note?.id]);

  const id = useId();
  if (!render || !note) return null;
  const alone = note.id === "git";
  return (
    <div
      className={`status-stack is-island${leaving ? " is-leaving" : ""}${open ? " is-open" : ""}`}
      data-testid="status-stack"
      ref={slot}
      onPointerEnter={(e) => e.pointerType === "mouse" && setHeld(true)}
      onPointerLeave={() => setHeld(false)}
      onFocus={(e) => e.target.matches(":focus-visible") && setHeld(true)}
      onBlur={(e) => !e.currentTarget.contains(e.relatedTarget as Node | null) && setHeld(false)}
    >
      <div className="island" ref={surface}>
        <button
          ref={pill}
          type="button"
          className="island-pill"
          aria-label={alone ? undefined : `Chat status: ${note.label}${note.detail ? `, ${note.detail}` : ""}`}
          aria-expanded={(alone || note.id === "ask") && !open ? undefined : open}
          aria-controls={open ? id : undefined}
          title={alone && !open ? "Git status: open for files and diffs" : undefined}
          data-testid={alone && !open ? "git-row" : "island-pill"}
          onClick={() => (open ? close() : act(note))}
        >
          {gone && gone.id !== note.id ? <Words key={gone.id} note={gone} git={git} open={open} leaving /> : null}
          <Words key={note.id} note={note} git={git} open={open} />
        </button>
        {body.render && section ? (
          <div className={`island-body${body.leaving ? " is-leaving" : ""}`} id={id} ref={bodyEl} role="region" aria-label="Chat status" inert={body.leaving}>
            {have.length > 1 ? (
              <Segmented label="Status sections" value={section} options={have.map((value) => ({ value, label: SECTION_LABEL[value] }))} onChange={setPicked} />
            ) : null}
            <div className="stack-body" key={section}>{sections[section]}</div>
          </div>
        ) : null}
      </div>
      {beside.render && other ? (
        <button
          ref={bubbleEl}
          type="button"
          className={`island-bubble${beside.leaving ? " is-leaving" : ""}`}
          aria-label={`${other.id === "git" ? "Git status" : "Chat status"}: ${other.label}${other.detail ? `, ${other.detail}` : ""}`}
          title={other.id === "git" ? "Git status: open for files and diffs" : other.label}
          data-testid={other.id === "git" && !beside.leaving ? "git-row" : "island-bubble"}
          inert={beside.leaving}
          onClick={() => act(other)}
        >
          <Mark note={other} />
          {other.short ? <span key={other.id} className="island-short">{other.short}</span> : null}
        </button>
      ) : null}
      <span className="visually-hidden" role="status">{open ? "" : shownPeek ? `${shownPeek.label}${shownPeek.detail ? `: ${shownPeek.detail}` : ""}` : (input.notice ?? "")}</span>
    </div>
  );
}
