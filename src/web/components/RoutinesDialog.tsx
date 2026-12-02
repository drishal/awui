// Routines: a prompt on a cadence, in a project, on a harness. The server runs
// them (the 30 s tick in index.ts) with no browser open; this dialog is how they
// are made, turned off, run once, read back (their last few runs), and removed.
import { useEffect, useState } from "react";
import type { BotProfile, HarnessStatus, HeartbeatView, RoomSummary, Routine, RoutineOutcome, RoutineRun, WorkspaceInfo } from "../../shared/protocol.js";
import type { RoutineCadence } from "../../shared/routine-schedule.js";
import { cadenceLabel } from "../../shared/routine-schedule.js";
import { api, errorText } from "../api.js";
import { IconCopy, IconX } from "../icons.js";
import { CopyButton } from "./CopyButton.js";
import { Dialog } from "./Dialog.js";

const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
/** A few expressions worth one click, in the same five fields the cron box takes. */
const CRON_PRESETS = ["*/15 * * * *", "0 * * * *", "0 9 * * 1-5", "30 18 * * 5"];
/** How many of a routine's last runs its row shows: enough to see a couple of nights, not a log. */
const RUN_ROWS_PER_ROUTINE = 3;
type Kind = RoutineCadence["kind"];

/** How a run ended, in the list's words: "posted 09:00", "quiet 09:00", "skipped 09:00 — precheck exited 1". */
function outcomeWords(outcome: RoutineOutcome): string {
  switch (outcome) {
    case "posted":
      return "posted";
    case "quiet":
      return "quiet";
    case "skipped":
      return "skipped";
    case "failed":
      return "failed";
    case "launched":
      return "running";
  }
}

/** When a run happened, as the list's rows show it. */
function runWhen(run: RoutineRun): string {
  return new Date(run.startedAt).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
}

/** A heartbeat's interval, as its row says it: "5m", "45m", "2h", "1d". */
function beatInterval(ms: number): string {
  const minutes = Math.round(ms / 60_000);
  if (minutes < 60) return `${minutes}m`;
  const hours = minutes / 60;
  if (hours < 24) return `${Number.isInteger(hours) ? hours : hours.toFixed(1)}h`;
  return `${Math.round(hours / 24)}d`;
}

/** How the last slot ended, in the list's words: "posted 09:00", "skipped 09:00 — precheck exited 1". */
function outcomeText(routine: Routine): string {
  if (!routine.lastRunOutcome) return "";
  const at = routine.lastRunAt ? new Date(routine.lastRunAt).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : "";
  const verb = outcomeWords(routine.lastRunOutcome);
  const when = at ? `${verb} ${at}` : verb;
  return routine.lastRunDetail ? `${when} — ${routine.lastRunDetail}` : when;
}

export function RoutinesDialog({ harnesses, workspaces, bots, rooms, onClose, onOpenChat }: { harnesses: HarnessStatus[]; workspaces: WorkspaceInfo[]; bots: BotProfile[]; rooms: RoomSummary[]; onClose: () => void; onOpenChat: (chatId: string) => void }) {
  const [routines, setRoutines] = useState<Routine[] | null>(null);
  /** The last few runs of each routine, newest first (the server keeps the full history). */
  const [runs, setRuns] = useState<RoutineRun[]>([]);
  /** Agent-scheduled heartbeats, newest first (the orchestration surface's schedules). */
  const [heartbeats, setHeartbeats] = useState<HeartbeatView[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [name, setName] = useState("");
  const [prompt, setPrompt] = useState("");
  const [precheck, setPrecheck] = useState("");
  const [harnessId, setHarnessId] = useState(harnesses[0]?.id ?? "");
  /** Run as this bot (its harness, memory, and budget); empty runs as today on the Agent above. */
  const [botId, setBotId] = useState("");
  /** Post the prompt into this room instead of opening a chat; empty opens a chat as today. */
  const [roomId, setRoomId] = useState("");
  const [workspaceId, setWorkspaceId] = useState(workspaces[0]?.id ?? "");
  const [kind, setKind] = useState<Kind>("daily");
  const [time, setTime] = useState("09:00");
  const [minute, setMinute] = useState(0);
  const [weekday, setWeekday] = useState(1);
  const [cron, setCron] = useState("0 9 * * 1-5");
  const [onceAt, setOnceAt] = useState("");
  const [timezone, setTimezone] = useState("");
  /** The optional stops: no run after a date, after a number of runs, or long after a missed slot. */
  const [until, setUntil] = useState("");
  const [maxRuns, setMaxRuns] = useState("");
  const [grace, setGrace] = useState("");
  /** The webhook trigger: on when checked, with its filters; the secret is minted on save. */
  const [hookOn, setHookOn] = useState(false);
  const [hookHeader, setHookHeader] = useState("x-github-event");
  const [hookHeaderValue, setHookHeaderValue] = useState("");
  const [hookPath, setHookPath] = useState("");
  const [hookPathValue, setHookPathValue] = useState("");
  const [hookDedupe, setHookDedupe] = useState("");

  const load = async () => {
    try {
      const [list, history, beats] = await Promise.all([
        api<{ routines: Routine[] }>("/api/routines"),
        api<{ runs: RoutineRun[] }>(`/api/routines/runs?limit=${RUN_ROWS_PER_ROUTINE * 4}`),
        api<{ heartbeats: HeartbeatView[] }>("/api/heartbeats"),
      ]);
      setRoutines(list.routines);
      setRuns(history.runs);
      setHeartbeats(beats.heartbeats);
    } catch (failure) {
      setError(errorText(failure));
    }
  };
  useEffect(() => {
    void load();
  }, []);

  const cadence = (): RoutineCadence => {
    if (kind === "hourly") return { kind: "hourly", minute };
    if (kind === "cron") return { kind: "cron", expr: cron.trim() };
    if (kind === "once") return { kind: "once", at: new Date(onceAt).getTime() };
    const [h, m] = time.split(":").map(Number);
    const hour = h ?? 9;
    const at = m ?? 0;
    return kind === "weekly" ? { kind: "weekly", weekday, hour, minute: at } : { kind, hour, minute: at };
  };

  /** The stops as the wire takes them: empty boxes are no limit at all. */
  const limits = () => ({
    timezone: timezone.trim(),
    until: until ? new Date(`${until}T23:59`).getTime() : null,
    maxRuns: maxRuns.trim() ? Number(maxRuns) : null,
    graceMinutes: grace.trim() ? Number(grace) : 0,
  });

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      const hook = hookOn
        ? { secret: "", header: hookHeader.trim(), headerValue: hookHeaderValue.trim(), path: hookPath.trim(), pathValue: hookPathValue.trim(), dedupePath: hookDedupe.trim() }
        : null;
      const bot = botId ? bots.find((b) => b.id === botId) ?? null : null;
      if (bot && bot.harnessId !== harnessId) {
        setError(`"${bot.name}" runs on ${bot.harnessId}; pick that Agent or another bot.`);
        setBusy(false);
        return;
      }
      await api<Routine>("/api/routines", { method: "PUT", body: { name: name.trim(), prompt: prompt.trim(), harnessId, workspaceId, cadence: cadence(), precheck: precheck.trim(), ...limits(), hook, botId: botId || null, roomId: roomId || null } });
      setName("");
      setPrompt("");
      setBotId("");
      setRoomId("");
      setPrecheck("");
      setUntil("");
      setMaxRuns("");
      setGrace("");
      setHookOn(false);
      await load();
    } catch (failure) {
      setError(errorText(failure));
    } finally {
      setBusy(false);
    }
  };

  /** The PUT replaces the whole routine, so the row's fields go back with a new flag. */
  const setEnabled = async (routine: Routine, enabled: boolean) => {
    setError(null);
    // The checkbox answers at once; the PUT confirms it, and a failure reloads the
    // truth rather than leaving the row saying something the server does not.
    setRoutines((current) => current?.map((r) => (r.id === routine.id ? { ...r, enabled } : r)) ?? current);
    try {
      await api("/api/routines", {
        method: "PUT",
        body: {
          id: routine.id,
          name: routine.name,
          prompt: routine.prompt,
          harnessId: routine.harnessId,
          workspaceId: routine.workspaceId,
          cadence: routine.cadence,
          precheck: routine.precheck,
          timezone: routine.timezone,
          until: routine.until,
          maxRuns: routine.maxRuns,
          graceMinutes: routine.graceMinutes,
          botId: routine.botId,
          roomId: routine.roomId,
          enabled,
        },
      });
      await load();
    } catch (failure) {
      setError(errorText(failure));
      await load();
    }
  };

  const remove = async (routine: Routine) => {
    setError(null);
    try {
      await api(`/api/routines/${encodeURIComponent(routine.id)}`, { method: "DELETE" });
      await load();
    } catch (failure) {
      setError(errorText(failure));
    }
  };

  /** Where a sender posts this routine's webhook (the page's own origin, so it works from anywhere awui is reached). */
  const hookUrl = (routine: Routine) => `${window.location.origin}/api/hooks/${routine.id}`;

  /** Run a routine now, without moving its own slot: the same work its next tick would do. */
  const runNow = async (routine: Routine) => {
    setError(null);
    try {
      await api(`/api/routines/${encodeURIComponent(routine.id)}/run`, { method: "POST" });
      await load();
    } catch (failure) {
      setError(errorText(failure));
    }
  };

  /** Cancel an agent's heartbeat user-side: it will not beat again. */
  const cancelHeartbeat = async (heartbeat: HeartbeatView) => {
    setError(null);
    try {
      await api(`/api/heartbeats/${encodeURIComponent(heartbeat.id)}`, { method: "DELETE" });
      await load();
    } catch (failure) {
      setError(errorText(failure));
    }
  };

  const canSave = Boolean(name.trim() && prompt.trim() && harnessId && workspaceId) && !busy;
  /** This routine's newest runs, as its row shows them. */
  const runsFor = (routineId: string) => runs.filter((run) => run.routineId === routineId).slice(0, RUN_ROWS_PER_ROUTINE);

  return (
    <Dialog title="Routines" onClose={onClose} className="routines">
      <div className="routines-body">
        {routines === null ? <p className="muted">Loading…</p> : null}
        {routines?.length === 0 ? <p className="muted">No routines yet.</p> : null}
        {routines && routines.length > 0 ? (
          <ul className="routines-list" aria-label="Routines">
            {routines.map((routine) => (
              <li key={routine.id} className="routine-row">
                <div className="routine-row-main">
                  <label className="routine-main">
                    <input type="checkbox" checked={routine.enabled} aria-label={`Enable ${routine.name}`} onChange={(e) => void setEnabled(routine, e.target.checked)} />
                    <span className="routine-name">{routine.name}</span>
                    <span className="routine-when">
                      {cadenceLabel(routine.cadence)}
                      {routine.timezone ? ` (${routine.timezone})` : ""} · {routine.nextRunAt === null ? "no further run" : `next ${new Date(routine.nextRunAt).toLocaleString()}`}
                    </span>
                    {routine.botId ? <span className="routine-precheck">as {bots.find((b) => b.id === routine.botId)?.name ?? routine.botId}</span> : null}
                    {routine.roomId ? <span className="routine-precheck">into {rooms.find((r) => r.id === routine.roomId)?.name ?? routine.roomId}</span> : null}
                    {routine.halted ? <span className="routine-halted">{routine.halted}</span> : null}
                    {routine.precheck ? (
                      <span className="routine-precheck" title={routine.precheck}>
                        precheck: {routine.precheck}
                      </span>
                    ) : null}
                    {routine.lastRunOutcome ? (
                      <span className={`routine-outcome routine-outcome-${routine.lastRunOutcome}`} title={routine.lastRunDetail ?? undefined}>
                        {outcomeText(routine)}
                      </span>
                    ) : null}
                  </label>
                  {routine.hook ? (
                    <span className="routine-hook">
                      <span className="routine-hook-line">
                        webhook <code>{hookUrl(routine)}</code>
                        <CopyButton className="ghost-icon" icon={<IconCopy size={12} />} label={`Copy ${routine.name}'s webhook URL`} onCopy={() => navigator.clipboard?.writeText(hookUrl(routine))} />
                      </span>
                      <span className="routine-hook-line">
                        secret <code>{routine.hook.secret}</code>
                        <CopyButton className="ghost-icon" icon={<IconCopy size={12} />} label={`Copy ${routine.name}'s webhook secret`} onCopy={() => navigator.clipboard?.writeText(routine.hook?.secret ?? "")} />
                      </span>
                    </span>
                  ) : null}
                  {runsFor(routine.id).length > 0 ? (
                    <ul className="routine-runs" aria-label={`Recent runs of ${routine.name}`}>
                      {runsFor(routine.id).map((run) => (
                        <li key={run.id} className={`routine-run routine-outcome-${run.outcome}`}>
                          <span className="routine-run-when">{runWhen(run)}</span>
                          <span className="routine-run-words" title={run.detail ?? undefined}>
                            {run.detail ? `${outcomeWords(run.outcome)} — ${run.detail}` : outcomeWords(run.outcome)}
                          </span>
                          {run.chatId ? (
                            <button type="button" className="link-btn" onClick={() => onOpenChat(run.chatId as string)}>
                              Open
                            </button>
                          ) : null}
                        </li>
                      ))}
                    </ul>
                  ) : null}
                </div>
                <button type="button" className="btn btn-ghost btn-small" aria-label={`Run ${routine.name} now`} onClick={() => void runNow(routine)}>
                  Run now
                </button>
                <button type="button" className="icon-btn" aria-label={`Delete ${routine.name}`} onClick={() => void remove(routine)}>
                  <IconX size={13} />
                </button>
              </li>
            ))}
          </ul>
        ) : null}

        {heartbeats.length > 0 ? (
          <div className="routines-agent">
            <h3>Agent heartbeats</h3>
            <ul className="routines-list" aria-label="Agent heartbeats">
              {heartbeats.map((heartbeat) => (
                <li key={heartbeat.id} className="routine-row routine-row-agent">
                  <div className="routine-row-main">
                    <label className="routine-main">
                      <span className="routine-name">{heartbeat.name}</span>
                      <span className="routine-when">
                        every {beatInterval(heartbeat.intervalMs)} · {heartbeat.cancelledAt !== null ? "cancelled" : heartbeat.halted ? heartbeat.halted : heartbeat.nextRunAt === null ? "no further run" : `next ${new Date(heartbeat.nextRunAt).toLocaleString()}`}
                      </span>
                      <span className="routine-provenance" title={heartbeat.ownerSessionId}>
                        scheduled by an agent
                      </span>
                      {heartbeat.lastRunOutcome ? (
                        <span className={`routine-outcome routine-outcome-${heartbeat.lastRunOutcome}`} title={heartbeat.lastRunDetail ?? undefined}>
                          {outcomeWords(heartbeat.lastRunOutcome)}
                          {heartbeat.lastRunDetail ? ` — ${heartbeat.lastRunDetail}` : ""}
                        </span>
                      ) : null}
                    </label>
                  </div>
                  <button type="button" className="btn btn-ghost btn-small" aria-label={`Cancel ${heartbeat.name}`} disabled={heartbeat.cancelledAt !== null} onClick={() => void cancelHeartbeat(heartbeat)}>
                    Cancel
                  </button>
                </li>
              ))}
            </ul>
          </div>
        ) : null}

        <form
          className="routines-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (canSave) void save();
          }}
        >
          <h3>New routine</h3>
          <p className="muted routines-hint">
            A team sync posts one prompt into a room each morning.{" "}
            <button
              type="button"
              className="link-btn"
              onClick={() => {
                setName((previous) => (previous.trim() ? previous : "Team sync"));
                setPrompt("Summarize what the team finished, what is blocked on you, and what runs next. Spend so far, in one line.");
                setKind("daily");
                setTime("09:00");
              }}
            >
              Fill a team sync
            </button>
          </p>
          <input className="input" aria-label="Routine name" placeholder="Nightly review" value={name} onChange={(e) => setName(e.target.value)} />
          <textarea className="input" aria-label="Prompt" rows={3} placeholder="Review today's commits and list what needs me." value={prompt} onChange={(e) => setPrompt(e.target.value)} />
          <input className="input" aria-label="Precheck command" placeholder="Optional precheck command: run in the project first, a non-zero exit skips this run" value={precheck} onChange={(e) => setPrecheck(e.target.value)} />
          <p className="muted routines-hint">Runs only when this command exits 0 — the cheapest cost control, so keep one where a quiet slot is fine.</p>
          <div className="routines-picks">
            <label>
              Project
              <select aria-label="Project" value={workspaceId} onChange={(e) => setWorkspaceId(e.target.value)}>
                {workspaces.map((w) => (
                  <option key={w.id} value={w.id}>
                    {w.name}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Agent
              <select aria-label="Agent" value={harnessId} onChange={(e) => setHarnessId(e.target.value)}>
                {harnesses.map((h) => (
                  <option key={h.id} value={h.id}>
                    {h.displayName}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Bot
              <select
                aria-label="Bot"
                value={botId}
                onChange={(e) => {
                  const next = e.target.value;
                  // The save takes one target: a new bot choice replaces a room choice.
                  setBotId(next);
                  if (next) setRoomId("");
                  const bot = bots.find((b) => b.id === next);
                  if (bot) setHarnessId(bot.harnessId);
                }}
              >
                <option value="">No bot (run as today)</option>
                {bots.map((b) => (
                  <option key={b.id} value={b.id}>
                    {b.name} · {b.harnessId}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Room
              <select aria-label="Room" value={roomId} onChange={(e) => {
                const next = e.target.value;
                // A room routine posts there instead of opening a chat as a bot.
                setRoomId(next);
                if (next) setBotId("");
              }}>
                <option value="">No room (open a chat)</option>
                {rooms
                  .filter((r) => !r.archived)
                  .map((r) => (
                    <option key={r.id} value={r.id}>
                      {r.name}
                    </option>
                  ))}
              </select>
            </label>
          </div>
          <p className="muted routines-hint">Choose a bot or a room, not both. A bot routine runs as that bot with its settings, memory, and budget. A room routine posts the prompt there instead. Leave both empty to run as today.</p>
          <div className="routines-picks">
            <label>
              When
              <select aria-label="When" value={kind} onChange={(e) => setKind(e.target.value as Kind)}>
                <option value="hourly">Hourly</option>
                <option value="daily">Daily</option>
                <option value="weekdays">Weekdays</option>
                <option value="weekly">Weekly</option>
                <option value="cron">Cron</option>
                <option value="once">Once</option>
              </select>
            </label>
            {kind === "hourly" ? (
              <label>
                Minute
                <input type="number" min={0} max={59} aria-label="Minute" value={minute} onChange={(e) => setMinute(Math.max(0, Math.min(59, Number(e.target.value) || 0)))} />
              </label>
            ) : kind === "cron" ? null : kind === "once" ? (
              <label>
                At
                <input type="datetime-local" aria-label="Once at" value={onceAt} onChange={(e) => setOnceAt(e.target.value)} />
              </label>
            ) : (
              <label>
                At
                <input type="time" aria-label="At" value={time} onChange={(e) => setTime(e.target.value)} />
              </label>
            )}
            <label>
              Timezone
              <input className="input input-short" aria-label="Timezone" placeholder="this machine" value={timezone} onChange={(e) => setTimezone(e.target.value)} />
            </label>
            {kind === "weekly" ? (
              <label>
                Day
                <select aria-label="Day" value={weekday} onChange={(e) => setWeekday(Number(e.target.value))}>
                  {WEEKDAYS.map((day, index) => (
                    <option key={day} value={index}>
                      {day}
                    </option>
                  ))}
                </select>
              </label>
            ) : null}
          </div>
          {kind === "cron" ? (
            <div className="routines-cron">
              <label>
                Cron
                <input className="input" aria-label="Cron expression" placeholder="0 9 * * 1-5" value={cron} onChange={(e) => setCron(e.target.value)} />
              </label>
              <div className="routines-presets">
                {CRON_PRESETS.map((preset) => (
                  <button key={preset} type="button" className="btn btn-ghost btn-small" onClick={() => setCron(preset)}>
                    {preset}
                  </button>
                ))}
              </div>
              <p className="muted routines-hint">minute hour day-of-month month day-of-week: *, a number, a-b, */n, or a comma list.</p>
            </div>
          ) : null}
          <div className="routines-picks">
            <label>
              Stop after
              <input type="date" aria-label="Runs until" value={until} onChange={(e) => setUntil(e.target.value)} />
            </label>
            <label>
              Runs
              <input className="input input-short" type="number" min={1} max={10000} aria-label="At most this many runs" placeholder="no limit" value={maxRuns} onChange={(e) => setMaxRuns(e.target.value)} />
            </label>
            <label>
              Grace (min)
              <input className="input input-short" type="number" min={0} max={1440} aria-label="Grace minutes" placeholder="no limit" value={grace} onChange={(e) => setGrace(e.target.value)} />
            </label>
          </div>
          <label className="routines-check">
            <input type="checkbox" checked={hookOn} aria-label="Start on a webhook" onChange={(e) => setHookOn(e.target.checked)} />
            Start on a webhook too
          </label>
          {hookOn ? (
            <div className="routines-picks routines-hook-form">
              <label>
                Header
                <input className="input input-short" aria-label="Webhook header" placeholder="x-github-event" value={hookHeader} onChange={(e) => setHookHeader(e.target.value)} />
              </label>
              <label>
                Must equal
                <input className="input input-short" aria-label="Webhook header value" placeholder="pull_request" value={hookHeaderValue} onChange={(e) => setHookHeaderValue(e.target.value)} />
              </label>
              <label>
                Body path
                <input className="input input-short" aria-label="Webhook body path" placeholder="action" value={hookPath} onChange={(e) => setHookPath(e.target.value)} />
              </label>
              <label>
                Must equal
                <input className="input input-short" aria-label="Webhook body value" placeholder="opened" value={hookPathValue} onChange={(e) => setHookPathValue(e.target.value)} />
              </label>
              <label>
                Dedupe path
                <input className="input input-short" aria-label="Webhook dedupe path" placeholder="delivery id in the body" value={hookDedupe} onChange={(e) => setHookDedupe(e.target.value)} />
              </label>
            </div>
          ) : null}
          {hookOn ? (
            <p className="muted routines-hint">
              Signed with the routine's own secret (HMAC-SHA256 in <code>X-Awui-Signature</code>, or GitHub's <code>X-Hub-Signature-256</code>); the URL and secret appear here once the routine is saved.
              <code>{"{{webhook}}"}</code> in the prompt is where the delivery's JSON goes (bounded).
            </p>
          ) : null}
          {error ? (
            <p className="routines-error" role="alert">
              {error}
            </p>
          ) : null}
          <div className="dialog-actions">
            <button type="button" className="btn btn-ghost" onClick={onClose}>
              Close
            </button>
            <button type="submit" className="btn btn-primary" disabled={!canSave}>
              Add routine
            </button>
          </div>
        </form>
      </div>
    </Dialog>
  );
}
