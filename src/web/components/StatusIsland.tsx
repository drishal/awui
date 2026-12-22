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
//
// It moves like liquid (island-motion.ts has the numbers). Opening pours the surface out of the pill: it thins and its
// corners bloom on the way, runs a few pixels past its size, and its contents come into focus once it has most of it.
// Shutting pinches back in quicker. Under the pointer the pill swells, a press squeezes it, and the bubble beside it
// tears off along a neck.
import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { stepSpring, type SpringState } from "../effort-spring.js";
import { appear, bloom, damped, neckPath, OUT, SHAPES, type Axis, type Shape, type ShapeMotion } from "../island-motion.js";
import { useDismiss, useLeave } from "../hooks.js";
import { IconAlertCircle, IconBranch, IconCheck, IconChevronDown, IconFile, IconQueue, IconTerminal, Spinner } from "../icons.js";
import { COALESCE_MS, islandBubble, islandEvent, islandNotes, NO_PEEK, peekAt, SECTION_LABEL, type IslandEvent, type IslandInput, type IslandMark, type IslandNote, type IslandSection } from "../island.js";
import { motionOff } from "../morph.js";
import { Rolling } from "./Rolling.js";
import { Segmented } from "./Segmented.js";

/** The widest a pill gets, and the widest the open surface does (px); both give way to a narrower composer. */
const PILL_MAX = 480;
const OPEN_MAX = 560;
/** Between the pill and the bubble beside it. */
const BUBBLE_GAP = 6;
/** How long the words that were replaced stay to fade (island.css). */
const WORDS_OUT_MS = 180;
/** How long a section that was left stays to slide out (island.css). */
const PAGE_OUT_MS = 180;
/** How far the pill swells under the pointer. It is grown, not scaled, so its words are as sharp as before; its foot stays. */
const SWELL_W = 14;
const SWELL_H = 4;
/** How far a press squeezes each part, and how hard a part is knocked (its size's velocity) by the pointer's arrival or a key. */
const SQUEEZE = { pill: 0.94, open: 0.988, bubble: 0.88 };
const KNOCK = { arrive: 1.1, arriveBubble: 3, key: -2.4 };

const AXES: readonly Axis[] = ["w", "h", "r", "x", "b", "o", "s", "t"];
/** The four washes the face can take from what it says. */
const TONE: Record<IslandMark, string> = { ask: "warn", warn: "warn", failed: "bad", done: "good", env: "good", busy: "live", progress: "live", git: "still", queue: "still", recap: "still" };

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
          {note.detail ? <span className="island-detail">{note.progress ? <Rolling text={note.detail} /> : note.detail}</span> : null}
        </>
      )}
      {open || (note.id !== "git" && note.id !== "ask") ? <span className="island-nudge"><IconChevronDown size={12} className="fold-chevron island-chevron" /></span> : null}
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
  // The section that was left slides out as the next one slides in from the side its tab is on.
  const [page, setPage] = useState<{ from: IslandSection; dir: 1 | -1 } | null>(null);
  const paging = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(paging.current), []);
  const turnTo = (to: IslandSection) => {
    if (section && section !== to) {
      setPage({ from: section, dir: have.indexOf(to) > have.indexOf(section) ? 1 : -1 });
      window.clearTimeout(paging.current);
      paging.current = window.setTimeout(() => setPage((now) => now && { ...now, from: to }), PAGE_OUT_MS);
    }
    setPicked(to);
  };
  const openAt = (at: IslandSection | null) => {
    setPage(null);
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
  const goal = useRef<Shape>({ w: 0, h: 0, r: 0, x: 0, b: 0, o: 0, s: 1, t: 1 });
  // The pill's own width without what the pointer adds, so coming back to it never grows it twice.
  const plain = useRef(0);
  const neck = useRef<SVGSVGElement>(null);
  const dampings = useRef<Record<Axis, number> | null>(null);
  const motion = useRef<ShapeMotion>("settle");
  // The part under the pointer, and the one being pressed.
  const over = useRef<"pill" | "bubble" | null>(null);
  const down = useRef<"pill" | "bubble" | null>(null);
  const bubbleWidth = useRef(0);
  const rowHeight = useRef(0);
  const ride = useRef(0);
  const frame = useRef<number | undefined>(undefined);

  const draw = useCallback(() => {
    const s = springs.current;
    const box = surface.current;
    if (!s || !box) return;
    const mid = bloom(s.o.x);
    const width = Math.max(0, s.w.x * (1 - 0.05 * mid));
    box.style.width = `${width}px`;
    box.style.height = `${Math.max(0, s.h.x)}px`;
    box.style.borderRadius = `${Math.max(0, s.r.x + 14 * mid)}px`;
    box.style.transform = `translateX(calc(-50% + ${s.x.x}px)) scale(${s.s.x})`;
    // The words stay in the middle of a pill that swells, and at that height along the foot of what opens.
    if (pill.current) pill.current.style.height = `${Math.max(0, Math.min(s.h.x, rowHeight.current + SWELL_H) - 2)}px`;
    const inside = bodyEl.current;
    if (inside) {
      // The contents hang from the surface's top edge: they pour up out of the pill with it, and another section's height
      // carries the tabs along instead of jumping them. What still lies over the pill's words fades out there. Shutting,
      // they stay where they are and the surface closes over them.
      if (motion.current !== "shut") ride.current = goal.current.h - s.h.x;
      inside.style.transform = `translate(-50%, ${ride.current}px)`;
      inside.style.maskImage = ride.current > 0.5 ? `linear-gradient(to top, transparent ${ride.current}px, var(--text) ${ride.current + 20}px)` : "";
      const clear = appear(s.o.x);
      inside.style.opacity = String(clear);
      inside.style.filter = clear < 1 ? `blur(${(1 - clear) * 8}px)` : "";
    }
    const other = bubbleEl.current;
    if (!other) return;
    // It comes out from behind the pill's end, joined to it by a neck until the gap is wide enough to break it.
    const out = Math.max(0, s.b.x);
    const wide = bubbleWidth.current;
    const size = (OUT.from + (1 - OUT.from) * Math.min(1, out)) * s.t.x;
    const end = s.x.x + (width * s.s.x) / 2;
    const gap = BUBBLE_GAP * out - (1 - Math.min(1, out)) * wide * OUT.behind;
    // Scaled about its centre, so its near edge is placed by hand.
    other.style.opacity = String(Math.min(1, out * 2.5));
    other.style.transform = `translateX(${end + gap - (wide * (1 - size)) / 2}px) scale(${size})`;
    const joined = s.b.v === 0 ? { fill: "", edge: "" } : neckPath({ end, height: s.h.x, radius: s.r.x + 14 * mid, near: end + gap, tall: rowHeight.current, size });
    neck.current?.querySelector(".is-face")?.setAttribute("d", joined.fill);
    neck.current?.querySelector(".is-edge")?.setAttribute("d", joined.edge);
  }, [pill]);

  const run = useCallback((to: Shape) => {
    goal.current = to;
    const at = springs.current;
    // How far each part has to go decides how hard it is held: the same few pixels past the mark, near or far.
    dampings.current = at ? damped(motion.current, at, to) : null;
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
        const stiffness = SHAPES[motion.current][axis];
        const damping = dampings.current?.[axis] ?? 2 * Math.sqrt(stiffness);
        for (let i = 0; i < parts; i++) stepSpring(s, target, stiffness, damping, dt / parts);
        const unit = axis === "b" || axis === "o" ? 0.004 : axis === "s" || axis === "t" ? 0.0008 : 0.15;
        if (Math.abs(target - s.x) > unit || Math.abs(s.v) > unit * 12) moving = true;
        else {
          s.x = target;
          s.v = 0;
        }
      }
      draw();
      frame.current = moving ? requestAnimationFrame(step) : undefined;
      if (moving) return;
      surface.current?.classList.remove("is-moving");
      if (motion.current === "shut") motion.current = "settle";
    };
    frame.current = requestAnimationFrame(step);
  }, [draw]);
  useEffect(() => () => {
    if (frame.current !== undefined) cancelAnimationFrame(frame.current);
    frame.current = undefined;
  }, []);

  // One read of the page per change, never per frame: the words' own width, the bubble's, and the open body's height.
  const wasOpen = useRef(open);
  const lateRef = useRef(false);
  useEffect(() => {
    if (!render) lateRef.current = true;
  }, [render]);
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
    const tall = row.clientHeight - 2;
    const opened = live.current.open && bodyEl.current;
    const own = (words?.offsetWidth ?? 0) + 2;
    rowHeight.current = tall + 2;
    const still = motionOff();
    const at = over.current;
    const pressed = down.current;
    if (!opened) plain.current = live.current.held && !force ? Math.max(own, Math.min(plain.current, room - taken)) : own;
    // The first time there is something to say it wells up from a dot; what a chat opens with is simply there.
    if (!springs.current && lateRef.current && !still) {
      springs.current = Object.fromEntries(AXES.map((axis) => [axis, { x: 0, v: 0 }])) as Record<Axis, SpringState>;
      Object.assign(springs.current, { w: { x: tall, v: 0 }, h: { x: tall + 2, v: 0 }, r: { x: (tall + 2) / 2, v: 0 }, s: { x: 0.5, v: 0 }, t: { x: 1, v: 0 } });
    }
    const swell = !opened && at === "pill" && !still;
    const h = opened ? tall + bodyEl.current!.offsetHeight + 2 : tall + 2 + (swell ? SWELL_H : 0);
    // Open and landed, whatever changes its height next is a turn of its contents, not the opening.
    if (opened && motion.current === "open" && springs.current && goal.current.o === 1 && h !== goal.current.h && Math.abs(springs.current.h.x - goal.current.h) < 1) motion.current = "turn";
    run({
      w: opened ? Math.min(OPEN_MAX, room) : Math.min(plain.current + (swell ? SWELL_W : 0), room - taken),
      h,
      r: opened ? 16 : h / 2,
      x: opened || !out ? 0 : -taken / 2,
      b: out ? 1 : 0,
      o: opened ? 1 : 0,
      s: still || pressed !== "pill" ? 1 : opened ? SQUEEZE.open : SQUEEZE.pill,
      t: still || pressed !== "bubble" ? 1 : SQUEEZE.bubble,
    });
  }, [run, pill]);
  const knock = (part: "pill" | "bubble", speed: number) => {
    if (springs.current && !motionOff()) springs.current[part === "pill" ? "s" : "t"].v = speed;
    measure(false);
  };
  // What the pointer does to a part goes straight to the springs: no render stands between a press and its give.
  const feel = (part: "pill" | "bubble") => ({
    onPointerEnter: (e: React.PointerEvent) => {
      if (e.pointerType !== "mouse") return;
      over.current = part;
      if (part === "bubble") knock(part, KNOCK.arriveBubble);
      else if (!live.current.open) knock(part, KNOCK.arrive);
    },
    onPointerLeave: () => { over.current = down.current = null; measure(false); },
    onPointerDown: (e: React.PointerEvent) => { if (e.button === 0) { down.current = part; measure(false); } },
    onPointerUp: () => { down.current = null; measure(false); },
    onPointerCancel: () => { over.current = down.current = null; measure(false); },
  });
  const words = note ? `${note.id}|${note.label}|${note.detail ?? ""}` : "";
  useLayoutEffect(() => {
    const changed = wasOpen.current !== open;
    wasOpen.current = open;
    if (changed) motion.current = open ? "open" : "shut";
    else if (!open && motion.current !== "shut") motion.current = "settle";
    if (!render) springs.current = null;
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
      <div className={`island is-tone-${TONE[note.mark]}${shownPeek ? " is-peek" : ""}`} ref={surface}>
        <button
          ref={pill}
          type="button"
          className="island-pill"
          data-no-ripple={open || undefined}
          aria-label={alone ? undefined : `Chat status: ${note.label}${note.detail ? `, ${note.detail}` : ""}`}
          aria-expanded={(alone || note.id === "ask") && !open ? undefined : open}
          aria-controls={open ? id : undefined}
          title={alone && !open ? "Git status: open for files and diffs" : undefined}
          data-testid={alone && !open ? "git-row" : "island-pill"}
          {...feel("pill")}
          onClick={(e) => {
            // A key has no down and up to follow: it knocks the part instead.
            if (e.detail === 0) knock("pill", KNOCK.key);
            if (open) close();
            else act(note);
          }}
        >
          {gone && gone.id !== note.id ? <Words key={gone.id} note={gone} git={git} open={open} leaving /> : null}
          <Words key={note.id} note={note} git={git} open={open} />
        </button>
        {body.render && section ? (
          <div className={`island-body${body.leaving ? " is-leaving" : ""}`} id={id} ref={bodyEl} role="region" aria-label="Chat status" inert={body.leaving}>
            {have.length > 1 ? (
              <Segmented label="Status sections" value={section} options={have.map((value) => ({ value, label: SECTION_LABEL[value] }))} onChange={turnTo} />
            ) : null}
            <div className="island-pages" style={{ "--page": page?.dir ?? 0 } as React.CSSProperties}>
              {page && page.from !== section && sections[page.from] ? <div className="stack-body is-leaving" key={page.from} inert aria-hidden="true">{sections[page.from]}</div> : null}
              <div className={`stack-body${page ? " is-turned" : ""}`} key={section}>{sections[section]}</div>
            </div>
          </div>
        ) : null}
      </div>
      {beside.render && other ? (
        <svg className={`island-neck is-tone-${TONE[note.mark]}`} width={1} height={1} aria-hidden="true" ref={neck}>
          <linearGradient id={`${id}-neck`}>
            <stop className={`is-tone-${TONE[note.mark]}`} offset="0.45" />
            <stop className={`is-tone-${TONE[other.mark]}`} offset="0.95" />
          </linearGradient>
          <path className="is-face" fill={`url(#${id}-neck)`} />
          <path className="is-edge" />
        </svg>
      ) : null}
      {beside.render && other ? (
        <button
          ref={bubbleEl}
          type="button"
          className={`island-bubble is-tone-${TONE[other.mark]}${beside.leaving ? " is-leaving" : ""}`}
          aria-label={`${other.id === "git" ? "Git status" : "Chat status"}: ${other.label}${other.detail ? `, ${other.detail}` : ""}`}
          title={other.id === "git" ? "Git status: open for files and diffs" : other.label}
          data-testid={other.id === "git" && !beside.leaving ? "git-row" : "island-bubble"}
          inert={beside.leaving}
          {...feel("bubble")}
          onClick={(e) => {
            if (e.detail === 0) knock("bubble", KNOCK.key);
            act(other);
          }}
        >
          <Mark note={other} />
          {other.short ? <span key={other.id} className="island-short">{other.progress ? <Rolling text={other.short} /> : other.short}</span> : null}
        </button>
      ) : null}
      <span className="visually-hidden" role="status">{open ? "" : shownPeek ? `${shownPeek.label}${shownPeek.detail ? `: ${shownPeek.detail}` : ""}` : (input.notice ?? "")}</span>
    </div>
  );
}
