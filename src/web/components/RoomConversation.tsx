// The room's transcript, drawn like a chat: the user's messages as the chat's
// bubbles (with the bots they addressed under them), then each direct run in
// rank order as a speaker line over a chat turn, with each consultation folded
// under the requester it belongs to. Nothing here invents a speaker: a
// consultation is titled with the two real members, and its consultant's
// block is the run. A bot that consults is one speaker: its request, the
// folds, and its answer after them share one speaker line.
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { ChatItem, NoticeAction, RoomInfo, RoomMemberView, RoomRecord } from "../../shared/protocol.js";
import { findMember } from "../room-state.js";
import { formatWhen } from "../turn-time.js";
import { IconChevronDown, IconInfo, IconWarning, Spinner } from "../icons.js";
import { BotRun, type RunSegment } from "./BotRun.js";
import { RunTranscript } from "./Conversation.js";
import { Collapse } from "./Collapse.js";

const PIN_DISTANCE_PX = 96;

type RunRecord = Extract<RoomRecord, { kind: "bot_run" }>;
type ConsultRecord = Extract<RoomRecord, { kind: "consultation" }>;

export function RoomConversation({
  room,
  records,
  live,
  hasOlder,
  loadingOlder,
  onLoadOlder,
  workspace,
  harnessName,
  queuedTurnIds,
  onRaiseBudget,
}: {
  room: RoomInfo;
  records: RoomRecord[];
  /** Output streaming for invocations whose record has not landed yet. */
  live: Array<{ invocationId: string; items: ChatItem[] }>;
  hasOlder: boolean;
  loadingOlder: boolean;
  onLoadOlder: () => void;
  workspace: string;
  harnessName: (harnessId: string) => string;
  /** Do what an awui-posted notice offers (a hit budget's Raise budget); absent leaves the line plain. */
  onRaiseBudget?: (action: NoticeAction) => void;
  /** Turns still waiting to run: their prompt shows once, in the queue above the composer, not here. */
  queuedTurnIds: ReadonlySet<string>;
}) {
  const scroll = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);

  // A reader who scrolled up keeps their place: only a pinned view follows new records.
  useEffect(() => {
    const el = scroll.current;
    if (el && pinned.current) el.scrollTop = el.scrollHeight;
  }, [records]);

  const onScroll = () => {
    const el = scroll.current;
    if (el) pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < PIN_DISTANCE_PX;
  };

  // A queued turn's prompt is drawn once, in the queue above the composer: the accepted
  // message record stays out of the transcript until its turn starts.
  const visible = useMemo(() => (queuedTurnIds.size === 0 ? records : records.filter((record) => !(record.kind === "user" && queuedTurnIds.has(record.turnId)))), [records, queuedTurnIds]);
  const groups = useMemo(() => groupByTurn(visible), [visible]);
  return (
    <div className="room-transcript" ref={scroll} onScroll={onScroll} aria-label={`${room.name} transcript`} data-testid="room-transcript">
      {hasOlder ? (
        <div className="room-older">
          <button type="button" className="btn btn-small" disabled={loadingOlder} onClick={onLoadOlder}>
            {loadingOlder ? "Loading…" : "Load older messages"}
          </button>
        </div>
      ) : null}
      {groups.length === 0 ? (
        <div className="room-empty">
          <p className="muted">
            {room.leadMemberId ? (
              <>
                Say something to the room: without an <code>@mention</code> it goes to the lead only.
              </>
            ) : (
              <>This room has no lead. Pick one in Members before sending a message.</>
            )}
          </p>
        </div>
      ) : null}
      {groups.map((group) => (
        <TurnGroup key={group.key} group={group} room={room} workspace={workspace} harnessName={harnessName} onRaiseBudget={onRaiseBudget} />
      ))}
      {live
        .filter((run) => run.items.length > 0)
        .map((run) => (
          <section key={run.invocationId} className="room-turn is-live" aria-label="Streaming output">
            <div className="bot-run is-running" data-testid="bot-run-live">
              <header className="bot-run-head">
                <span className="bot-dot" aria-hidden="true" />
                <span className="bot-name">A bot is working…</span>
                <span className="bot-status is-running">
                  <Spinner size={12} /> Working
                </span>
              </header>
              <div className="bot-run-body">
                <RunTranscript items={run.items} live workspace={workspace} />
              </div>
            </div>
          </section>
        ))}
    </div>
  );
}

interface Group {
  key: string;
  turnId: string | null;
  records: RoomRecord[];
}

/** Consecutive records of one turn, in seq order; a turn-less notice keeps its own place. */
function groupByTurn(records: RoomRecord[]): Group[] {
  const groups: Group[] = [];
  for (const record of records) {
    const turnId = record.turnId;
    const last = groups[groups.length - 1];
    if (last && (turnId === null || last.turnId === turnId)) last.records.push(record);
    else groups.push({ key: `${turnId ?? "note"}:${record.id}`, turnId, records: [record] });
  }
  return groups;
}

function TurnGroup({ group, room, workspace, harnessName, onRaiseBudget }: { group: Group; room: RoomInfo; workspace: string; harnessName: (id: string) => string; onRaiseBudget?: (action: NoticeAction) => void }) {
  const member = (id: string) => findMember(room, id);
  const records = group.records;
  const consultIds = new Set(records.filter((r) => r.kind === "consultation").map((r) => r.id));
  const fold = (consult: ConsultRecord) => (
    <ConsultationFold
      key={consult.id}
      consult={consult}
      runs={runsForConsult(records, consult.id)}
      from={member(consult.fromMemberId)}
      to={member(consult.toMemberId)}
      room={room}
      workspace={workspace}
      harnessName={harnessName}
    />
  );
  // Records already drawn inside an earlier speaker's turn.
  const drawn = new Set<string>();

  const rows: ReactNode[] = [];
  records.forEach((record, at) => {
    if (drawn.has(record.id)) return;
    switch (record.kind) {
      case "user":
        rows.push(<UserMessage key={record.id} record={record} member={member} />);
        break;
      case "notice":
        rows.push(<RoomNotice key={record.id} record={record} onRaiseBudget={onRaiseBudget} />);
        break;
      case "bot_run": {
        // A consultant's run draws inside its consultation's fold.
        if (record.consultOf && consultIds.has(record.consultOf)) break;
        // A bot that consults speaks once: its first run, the consultations it asked for, and the run that answers after them.
        const segments: RunSegment[] = [{ run: record }];
        let head: RunRecord = record;
        let asked = false;
        for (const next of records.slice(at + 1)) {
          if (next.kind === "consultation" && next.fromMemberId === record.memberId) {
            segments.push({ key: next.id, node: fold(next) });
            drawn.add(next.id);
            asked = true;
          } else if (next.kind === "bot_run" && next.consultOf) {
            continue;
          } else if (next.kind === "bot_run" && asked && next.memberId === record.memberId) {
            segments.push({ run: next });
            drawn.add(next.id);
            head = next;
            asked = false;
          } else if (next.kind !== "notice") {
            break;
          }
        }
        const waiting = head === record && segments.some((part) => "node" in part && records.some((r) => r.kind === "consultation" && r.id === part.key && r.outcome === "requested"));
        rows.push(<BotRun key={record.id} record={head} segments={segments} waiting={waiting} member={member(record.memberId)} harnessName={harnessName} workspace={workspace} />);
        break;
      }
      case "consultation":
        // A consultation whose requester's run is not in this group.
        rows.push(fold(record));
        break;
    }
  });
  return <section className="room-turn">{rows}</section>;
}

function runsForConsult(records: RoomRecord[], consultId: string): RunRecord[] {
  return records.filter((r): r is RunRecord => r.kind === "bot_run" && r.consultOf === consultId);
}

function UserMessage({ record, member }: { record: Extract<RoomRecord, { kind: "user" }>; member: (id: string) => RoomMemberView | null }) {
  const addressed = record.mentions.map((id) => ({
    handle: member(id)?.handle ?? "removed",
    name: member(id)?.name ?? "a removed member",
  }));
  // The chat's own bubble, with the time and who it went to under it where the chat puts a prompt's time.
  return (
    <div className="turn-prompt room-user" data-testid="room-user-message">
      <div className="bubble-stack">
        <div className="bubble">
          <span className="bubble-text">{record.text}</span>
        </div>
        <div className="room-user-meta">
          <span title={formatWhen(record.at)}>{formatWhen(record.at)}</span>
          {addressed.length > 0 ? (
            <span className="room-mentions" aria-label={`Addressed to ${addressed.map((a) => a.name).join(", ")}`}>
              {addressed.map((a, i) => (
                <span key={`${record.id}:${i}`} className="room-mention" title={a.name}>
                  @{a.handle}
                </span>
              ))}
            </span>
          ) : (
            <span className="room-mentions">to the lead</span>
          )}
        </div>
      </div>
    </div>
  );
}

/** A room notice in the chat's own notice style: a line with its icon, tinted by level, not a filled band. */
function RoomNotice({ record, onRaiseBudget }: { record: Extract<RoomRecord, { kind: "notice" }>; onRaiseBudget?: (action: NoticeAction) => void }) {
  return (
    <div className={`notice-row notice-${record.level}`} role={record.level === "error" ? "alert" : undefined}>
      <span className="notice-icon">{record.level === "info" ? <IconInfo size={14} /> : <IconWarning size={14} />}</span>
      <span className="notice-text">{record.text}</span>
      {record.action !== undefined && onRaiseBudget ? (
        <button type="button" className="notice-open" onClick={() => onRaiseBudget(record.action as NoticeAction)} aria-label="Raise budget: open the room editor at its spend caps">
          Raise budget
        </button>
      ) : null}
    </div>
  );
}

function ConsultationFold({
  consult,
  runs,
  from,
  to,
  room,
  workspace,
  harnessName,
}: {
  consult: ConsultRecord;
  runs: RunRecord[];
  from: RoomMemberView | null;
  to: RoomMemberView | null;
  room: RoomInfo;
  workspace: string;
  harnessName: (id: string) => string;
}) {
  const [open, setOpen] = useState(true);
  const fromName = from?.name ?? "A removed member";
  const toName = to?.name ?? "a removed member";
  const outcome = consult.outcome;
  return (
    <div className={`consult${open ? " is-open" : ""} is-${outcome}`} data-testid="consultation">
      <button type="button" className="consult-head" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        <IconChevronDown size={13} className="fold-chevron consult-chevron" />
        <span className="consult-who">
          {fromName} asked {toName}
        </span>
        <span className={`consult-outcome is-${outcome}`}>
          {outcome === "answered" ? "answered" : outcome === "refused" ? "not permitted" : outcome === "failed" ? "failed" : runs.length === 0 ? "waiting" : "answering"}
          {outcome === "requested" && runs.length === 0 ? <Spinner size={11} /> : null}
        </span>
      </button>
      <Collapse open={open} unfurl fill>
        <div className="consult-body">
          <blockquote className="consult-question">{consult.question}</blockquote>
          {consult.reason ? <p className="consult-reason">{consult.reason}</p> : null}
          {runs.map((run) => (
            <BotRun key={run.id} record={run} member={findMember(room, run.memberId)} harnessName={harnessName} workspace={workspace} nested />
          ))}
        </div>
      </Collapse>
    </div>
  );
}
