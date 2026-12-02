// A session's hover card (T3 Code's thread hover card): resting the mouse on a
// sidebar row shows its last prompt and the start of the answer, the model,
// how many turns, and the files it changed, without opening it. The preview
// is the server's read-only one (a live chat's state, else the harness's file,
// never starting the harness), fetched once per version of the session.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ProjectSession, SessionPreview } from "../../shared/protocol.js";
import { sessionPreview } from "../session-preview.js";
import { harnessColor } from "../harness-colors.js";
import { useCardPlace, type CardSide } from "../hover-card.js";
import { plainPreview } from "../session-groups.js";
import { agentStatusText } from "../agent-status.js";
import { handoff, land, pending } from "../morph.js";

/** The one handoff key every session card shares: a card closing leaves its box for whichever card opens next. */
const CARD_KEY = "session-card";

export function SessionCard({ s, anchor, side = "right", harnessName, project, branch = null, id, provenance }: { s: ProjectSession; anchor: DOMRect; /** "right" beside the row (the mouse), "below" under it (the keyboard, where the row must stay in view). */ side?: CardSide; harnessName: string; project: string; /** A branch the row could not say (not the trunk's, not its group head's). */ branch?: string | null; id: string; provenance?: string | null }) {
  const [data, setData] = useState<SessionPreview | null | undefined>(undefined);
  const card = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let live = true;
    void sessionPreview(s).then((p) => live && setData(p));
    return () => {
      live = false;
    };
  }, [s.id, s.updatedAt]);
  // Beside the row (or under it), kept inside the window once its height is known.
  const { left, top } = useCardPlace(card, anchor, side, [data]);
  // Moving the pointer from one row to the next closes one card and opens another, each row owning its own. Left
  // behind on close and claimed on open, the box makes it read as one card gliding between rows. It is decided
  // once, on the first draw: a card that arrives with a box waiting skips the fade-in it would otherwise play.
  // React may remove the old card and mount this one in a single commit, so the question is asked in a layout
  // effect (after the old card's cleanup has left its box, before the first paint) and answered on the node.
  const box = useRef<{ left: number; top: number; width: number; height: number } | null>(null);
  useLayoutEffect(() => {
    if (pending(CARD_KEY)) card.current?.classList.add("is-gliding");
  }, []);
  useLayoutEffect(() => {
    const el = card.current;
    if (el) { const r = el.getBoundingClientRect(); box.current = { left: r.left, top: r.top, width: r.width, height: r.height }; }
  }, [left, top, data]);
  useEffect(() => {
    // After the place has settled (the first draw is measured, then corrected), before the next paint.
    const frame = requestAnimationFrame(() => land(CARD_KEY, card.current, { duration: 220 }));
    return () => cancelAnimationFrame(frame);
  }, []);
  // A layout cleanup, not a passive one: the next card can open in the very next task, and a passive cleanup would not have left the box yet.
  useLayoutEffect(() => () => handoff(CARD_KEY, box.current), []);
  const model = data?.model?.split("/").pop();
  // The quiet facts the row folds into one glyph (or drops, for liveness): the card names them all.
  const marks = [
    s.liveChatId ? "Open in this server" : null,
    s.parked && !s.liveChatId ? "Parked; opening it resumes the session" : null,
    s.herdr ? `In a herdr pane (${s.herdr.status})` : null,
    s.handover ? "Handed to a terminal" : null,
  ].filter((fact): fact is string => fact !== null);
  return (
    <div ref={card} id={id} role="tooltip" className="session-card" style={{ left, top, ...harnessColor(s.harnessId) }}>
      <div className="session-card-title">{s.title}</div>
      <div className="session-card-meta">
        <span className="badge badge-harness">{harnessName}</span>
        {project ? <span>{project}</span> : null}
        {branch ? <span className="session-card-branch">{branch}</span> : null}
        {data ? <span>{data.turns === 1 ? "1 turn" : `${data.turns} turns`}</span> : null}
        {model ? <span className="session-card-model">{model}</span> : null}
      </div>
      {provenance ? <p className="session-card-provenance">{provenance}</p> : null}
      {marks.length > 0 ? <p className="session-card-marks">{marks.join(" · ")}</p> : null}
      {s.agentStatus ? <p className={`session-card-status is-${s.agentStatus.state}`}>{agentStatusText(s.agentStatus)}</p> : null}
      {data === undefined ? (
        <div className="session-card-loading muted">Loading…</div>
      ) : data === null ? (
        <div className="session-card-loading muted">No preview for this session</div>
      ) : (
        <>
          {data.prompt ? (
            <div className="session-card-prompt">
              <p className="session-card-clamp">{data.prompt}</p>
            </div>
          ) : null}
          {data.answer ? <p className="session-card-answer">{plainPreview(data.answer)}</p> : null}
          {data.files.length > 0 ? (
            <ul className="session-card-files" aria-label="Files changed">
              {data.files.map((f) => (
                <li key={f}>{f}</li>
              ))}
            </ul>
          ) : null}
        </>
      )}
    </div>
  );
}
