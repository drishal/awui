// What the status island looks like while it listens (StatusIsland.tsx turns into it): the voice as it was a moment
// ago running off to the left, the time, and the two ways out. Finished talking, the same bars settle and pass one
// swell along until the words are in the prompt.
import { useEffect, useRef, type Ref } from "react";
import { useNow } from "../hooks.js";
import { IconCheck, IconX, Spinner } from "../icons.js";
import { motionOff } from "../morph.js";
import { thinkingLevel, voiceElapsed } from "../voice.js";
import type { Dictation } from "./Dictation.js";

/** One bar and the space after it (px), and how much sound a bar holds. */
const BAR = 3;
const STEP = 6;
const BAR_MS = 72;

function Waveform({ level, listening }: { level: Dictation["level"]; listening: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const bars = useRef<number[]>([]);
  useEffect(() => {
    const el = canvas.current;
    const ink = el?.getContext("2d");
    if (!el || !ink) return;
    const [wide, tall, dense, still] = [el.clientWidth, el.clientHeight, window.devicePixelRatio || 1, motionOff()];
    el.width = Math.round(wide * dense);
    el.height = Math.round(tall * dense);
    ink.scale(dense, dense);
    ink.fillStyle = getComputedStyle(el).color;
    const many = Math.ceil(wide / STEP) + 1;
    const known = bars.current;
    while (known.length < many) known.unshift(0);
    const from = known.slice();
    const began = performance.now();
    let next = began + BAR_MS;
    let loudest = 0;
    const draw = (now: number) => {
      ink.clearRect(0, 0, wide, tall);
      const since = now - began;
      const shift = listening && !still ? 1 - Math.max(0, next - now) / BAR_MS : 0;
      for (let i = 0; i < known.length; i++) {
        const left = wide - BAR - (known.length - 1 - i + shift) * STEP + (listening ? STEP : 0);
        if (left < -BAR || left > wide) continue;
        const at = left / wide;
        let height = known[i]!;
        if (!listening) {
          const settle = still ? 1 : Math.min(1, since / 420);
          height = from[i]! + ((still ? 0.12 : thinkingLevel(at, since)) - from[i]!) * settle * (2 - settle);
        }
        const size = Math.max(BAR, height * tall);
        // It fades as it gets older, and never ends in a cut at either side.
        ink.globalAlpha = Math.min(1, Math.max(0, (left + BAR) / 28)) * (listening ? 0.35 + 0.65 * at : 0.45 + 0.55 * Math.min(1, height * 1.6)) * Math.min(1, (wide - left) / BAR);
        ink.beginPath();
        ink.roundRect(left, (tall - size) / 2, BAR, size, BAR / 2);
        ink.fill();
      }
    };
    const hear = (now: number) => {
      loudest = Math.max(loudest, level.current());
      // The newest bar grows with the sound until its time is up and the next one starts.
      known[known.length - 1] = Math.max(known.at(-1)!, loudest);
      if (now < next) return;
      // A stall is not replayed bar by bar.
      next = Math.max(next + BAR_MS, now);
      known.push(0);
      known.splice(0, known.length - many);
      loudest = 0;
    };
    // With no motion the bars still show that the microphone hears something: they change place, nothing glides.
    if (still) {
      draw(performance.now());
      if (!listening) return;
      const timer = window.setInterval(() => { next = 0; hear(performance.now()); draw(performance.now()); }, 250);
      return () => window.clearInterval(timer);
    }
    let frame = requestAnimationFrame(function step(now) {
      if (listening) hear(now);
      draw(now);
      frame = requestAnimationFrame(step);
    });
    return () => cancelAnimationFrame(frame);
  }, [level, listening]);
  return <canvas ref={canvas} className="island-voice-wave" aria-hidden="true" />;
}

export function VoiceFace({ voice, leaving, ref }: { voice: Dictation; leaving: boolean; ref: Ref<HTMLDivElement> }) {
  // Leaving, it is drawn as it last was.
  const last = useRef(voice.view);
  if (voice.view) last.current = voice.view;
  const listening = last.current?.phase === "recording";
  const now = useNow(listening && !leaving);
  // Held, letting go is what finishes it: a button nobody has a finger free for would only be in the way.
  const holding = listening && voice.mode === "hold";
  return (
    <div className={`island-voice${leaving ? " is-leaving" : ""}`} ref={ref} role="group" aria-label="Dictation" inert={leaving}>
      {holding ? <span className="island-voice-dot" aria-hidden="true" /> : (
        <button type="button" className="island-voice-btn" aria-label="Cancel dictation" title="Cancel dictation (Esc)" onPointerDown={(e) => e.preventDefault()} onClick={voice.cancel}>
          <IconX size={14} />
        </button>
      )}
      <Waveform level={voice.level} listening={listening} />
      {listening ? <span className="island-voice-time" aria-hidden="true">{voiceElapsed(now - (last.current?.started ?? now))}</span> : <span className="island-voice-hint" aria-hidden="true">Transcribing…</span>}
      {holding ? <span className="island-voice-hint">Release to finish</span> : (
        <button type="button" className="island-voice-btn is-done" aria-label="Finish dictation" title="Finish and write the words" disabled={!listening} onPointerDown={(e) => e.preventDefault()} onClick={voice.stop}>
          {listening ? <IconCheck size={15} /> : <Spinner size={14} />}
        </button>
      )}
      <span className="visually-hidden" role="status">{leaving ? "" : listening ? "Listening…" : "Transcribing…"}</span>
    </div>
  );
}
