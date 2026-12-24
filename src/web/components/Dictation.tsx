import { useCallback, useEffect, useRef, useState } from "react";
import { VOICE_MAX_BYTES, VOICE_MAX_SECONDS, type VoiceMode } from "../../shared/protocol.js";
import { transcribeAudio, errorText } from "../api.js";
import { useLatestCallback } from "../hooks.js";
import { IconMic, Spinner } from "../icons.js";
import { stopReading } from "../read-aloud.js";
import { isDictateKey, onMac, shortcutHint } from "../shortcuts.js";
import { microphoneError, soundLevel } from "../voice.js";

export interface DictationProps {
  voiceMode?: VoiceMode;
  voiceShortcutBlocked?: boolean;
  onVoiceError?: (message: string) => void;
}

type Phase = "permission" | "recording" | "transcribing";
interface Recording {
  controller: AbortController;
  phase: Phase;
  stream?: MediaStream;
  recorder?: MediaRecorder;
  /** Listens beside the recorder, for the island's waveform. */
  audio?: AudioContext;
  timer?: number;
  started: number;
  discard?: () => void;
  duration: number;
}

// The main and side composers can coexist. An explicit start releases the previous mic.
let activeMic: (() => void) | null = null;

const LIMIT_MS = VOICE_MAX_SECONDS * 1000;
const recorderType = () => typeof MediaRecorder === "undefined" ? undefined :
  ["audio/webm;codecs=opus", "audio/ogg;codecs=opus", "audio/mp4"].find((mime) => MediaRecorder.isTypeSupported(mime));

function release(recording: Recording) {
  window.clearTimeout(recording.timer);
  if (recording.recorder?.state === "recording") recording.recorder.stop();
  recording.stream?.getTracks().forEach((track) => track.stop());
  if (recording.audio && recording.audio.state !== "closed") void recording.audio.close();
}

/** Reads how loud the microphone is now. A browser that refuses costs the waveform, never the recording. */
function listen(recording: Recording, stream: MediaStream): () => number {
  try {
    const audio = new AudioContext();
    recording.audio = audio;
    const analyser = audio.createAnalyser();
    analyser.fftSize = 1024;
    audio.createMediaStreamSource(stream).connect(analyser);
    const samples = new Float32Array(analyser.fftSize);
    return () => {
      analyser.getFloatTimeDomainData(samples);
      return soundLevel(samples);
    };
  } catch {
    return () => 0;
  }
}

export function useDictation(mode: VoiceMode | undefined, blocked: boolean, onText: (text: string) => void, onError?: (text: string) => void, side = false) {
  const [view, setView] = useState<{ phase: Phase; started: number } | null>(null);
  const current = useRef<Recording | null>(null);
  // For the island: where a dictation starts from, how loud it is, and whether its words were written.
  const mic = useRef<HTMLButtonElement>(null);
  const level = useRef<() => number>(() => 0);
  const wrote = useRef(false);
  const deliver = useLatestCallback(onText);
  const report = useLatestCallback((message: string) => onError?.(message));
  const type = mode ? recorderType() : undefined;
  const available = Boolean(mode && type && navigator.mediaDevices?.getUserMedia);
  const unavailable = window.isSecureContext ? "This browser cannot record audio" : "Microphone access needs HTTPS or localhost";

  const end = useCallback((recording: Recording) => {
    if (current.current !== recording) return;
    current.current = null;
    if (activeMic === recording.discard) activeMic = null;
    recording.controller.abort();
    release(recording);
    setView(null);
  }, []);
  const cancel = useCallback(() => {
    if (current.current) end(current.current);
  }, [end]);
  const stop = useCallback(() => {
    const recording = current.current;
    if (!recording) return;
    if (recording.phase === "permission") {
      end(recording);
    } else if (recording.phase === "recording") {
      recording.duration = Math.max(1, Math.min(LIMIT_MS, Math.round(performance.now() - recording.started)));
      recording.phase = "transcribing";
      setView({ phase: recording.phase, started: Date.now() });
      release(recording);
    }
  }, [end]);

  const start = useCallback(async () => {
    if (!type || current.current) return;
    const recording: Recording = { controller: new AbortController(), phase: "permission", started: 0, duration: 0 };
    activeMic?.();
    // The microphone would hear it.
    stopReading();
    recording.discard = () => end(recording);
    activeMic = recording.discard;
    current.current = recording;
    wrote.current = false;
    setView({ phase: "permission", started: 0 });
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      recording.stream = stream;
      if (current.current !== recording) {
        release(recording);
        return;
      }
      const recorder = new MediaRecorder(stream, { mimeType: type, audioBitsPerSecond: 64_000 });
      recording.recorder = recorder;
      const chunks: Blob[] = [];
      let size = 0;
      recorder.ondataavailable = ({ data }) => {
        if (current.current !== recording || data.size === 0) return;
        size += data.size;
        if (size > VOICE_MAX_BYTES) {
          end(recording);
          report("Recordings can be up to 12 MB");
        } else {
          chunks.push(data);
        }
      };
      recorder.onerror = () => {
        if (current.current !== recording) return;
        end(recording);
        report("The microphone stopped recording");
      };
      recorder.onstop = async () => {
        if (current.current !== recording) return;
        if (recording.phase !== "transcribing") {
          end(recording);
          report("The microphone stopped recording");
          return;
        }
        try {
          const mime = type.split(";", 1)[0]!;
          const audio = new Blob(chunks, { type: mime });
          if (audio.size === 0) throw new Error("The recording is empty");
          const result = await transcribeAudio(audio, recording.duration, recording.controller.signal);
          if (current.current !== recording) return;
          if (result.text) {
            wrote.current = true;
            deliver(result.text);
          } else report("No speech was transcribed");
        } catch (error) {
          if (current.current === recording) report(errorText(error));
        } finally {
          end(recording);
        }
      };
      recorder.start(500);
      level.current = listen(recording, stream);
      recording.started = performance.now();
      recording.phase = "recording";
      recording.timer = window.setTimeout(stop, LIMIT_MS);
      setView({ phase: "recording", started: Date.now() });
    } catch (error) {
      if (current.current !== recording) return;
      end(recording);
      report(microphoneError(error));
    }
  }, [type, deliver, report, end, stop]);

  const trigger = useCallback(() => {
    if (current.current) stop();
    else if (available) void start();
  }, [available, start, stop]);

  useEffect(() => cancel, [cancel, mode]);
  useEffect(() => {
    if (!available) return;
    let held = false;
    const keyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && current.current) {
        event.preventDefault();
        event.stopImmediatePropagation();
        held = false;
        cancel();
        return;
      }
      const inSide = event.target instanceof Element && event.target.closest("[data-pane=side]") !== null;
      if (inSide !== side || blocked || event.defaultPrevented || document.querySelector("[aria-modal=true]") || !isDictateKey(event)) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      if (event.repeat) return;
      held = mode === "hold";
      if (held) void start();
      else trigger();
    };
    const keyUp = (event: KeyboardEvent) => {
      if (!held || !["KeyD", "ShiftLeft", "ShiftRight", "ControlLeft", "ControlRight", "MetaLeft", "MetaRight"].includes(event.code)) return;
      held = false;
      stop();
    };
    const blur = () => {
      if (mode === "hold" && current.current?.phase !== "transcribing") cancel();
      held = false;
    };
    // The mic never runs behind another tab, but a finished recording still gets its transcript.
    const visibility = () => { if (document.hidden && current.current?.phase !== "transcribing") cancel(); };
    window.addEventListener("keydown", keyDown, true);
    window.addEventListener("keyup", keyUp, true);
    window.addEventListener("blur", blur);
    window.addEventListener("pagehide", cancel);
    document.addEventListener("visibilitychange", visibility);
    return () => {
      window.removeEventListener("keydown", keyDown, true);
      window.removeEventListener("keyup", keyUp, true);
      window.removeEventListener("blur", blur);
      window.removeEventListener("pagehide", cancel);
      document.removeEventListener("visibilitychange", visibility);
    };
  }, [available, blocked, mode, side, cancel, start, stop, trigger]);

  return { view, mode, available, unavailable, start, trigger, stop, cancel, mic, level, wrote };
}

export type Dictation = ReturnType<typeof useDictation>;

export function DictateButton({ voice, disabled }: { voice: Dictation; disabled?: boolean }) {
  const phase = voice.view?.phase;
  const hold = voice.mode === "hold";
  const title = hold ? "Hold to dictate" : "Dictate";
  if (!voice.mode) return null;
  return (
    <button type="button" ref={voice.mic}
      className={`icon-btn composer-voice${phase === "recording" ? " is-on" : ""}`}
      aria-label={phase === "recording" ? "Stop dictation" : "Dictate"}
      aria-pressed={phase === "recording"}
      aria-busy={phase === "permission" || undefined}
      aria-keyshortcuts={onMac() ? "Meta+Shift+D" : "Control+Shift+D"}
      title={voice.available ? `${title} (${shortcutHint("dictate")})` : voice.unavailable}
      disabled={disabled || !voice.available || phase === "transcribing"}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        // Keep the caret in the editor while the mic is pressed.
        event.preventDefault();
        if (!hold) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        void voice.start();
      }}
      onPointerUp={(event) => { if (hold && event.button === 0) voice.stop(); }}
      onPointerCancel={() => { if (hold) voice.cancel(); }}
      onLostPointerCapture={() => { if (hold) voice.stop(); }}
      onContextMenu={(event) => { if (hold) event.preventDefault(); }}
      onKeyDown={(event) => {
        if (!hold || (event.key !== " " && event.key !== "Enter")) return;
        event.preventDefault();
        if (!event.repeat) void voice.start();
      }}
      onKeyUp={(event) => {
        if (!hold || (event.key !== " " && event.key !== "Enter")) return;
        event.preventDefault();
        voice.stop();
      }}
      onClick={(event) => { if (!hold || event.detail === 0) voice.trigger(); }}
    >
      {phase === "permission" ? <Spinner size={16} /> : <IconMic size={16} />}
    </button>
  );
}
