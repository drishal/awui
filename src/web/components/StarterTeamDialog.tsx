// The empty Team view's one-step form: a chief of staff on Awui, up to three specialists on installed editing
// harnesses, and the room named "Team" that they share. It draws only what starter-team.ts decided — the
// suggested seats, the words for what each seat may do, and the bot bodies it will send — and it writes through
// the Board routes the rest of the UI already uses: POST /api/bots, then POST /api/rooms with its members and the
// chief as lead. Nothing is created until the button is pressed, and a failure part-way removes what it made.
import { useEffect, useRef, useState } from "react";
import type { HarnessStatus, ModelInfo, WorkspaceInfo } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { createBot, createRoom, deleteBot } from "../rooms.js";
import { STARTER_CHIEF_HARNESS, STARTER_CHIEF_NAME, STARTER_ROOM_NAME, MAX_SPECIALISTS, ROLE_NAMES, SPECIALIST_ROLES, defaultSeats, editingHarnesses, nextRole, seatWords, starterPlan, type SpecialistRole, type SpecialistSeat, type StarterCreated } from "../starter-team.js";
import { capabilityWords } from "../team.js";
import { IconPlus, IconX } from "../icons.js";
import { Dialog } from "./Dialog.js";
import { FormRow } from "./FormRow.js";
import { Select } from "./Select.js";

export function StarterTeamDialog({
  harnesses,
  workspaces,
  defaultWorkspaceId,
  onCreated,
  onNotice,
  onClose,
}: {
  harnesses: HarnessStatus[];
  /** The projects a room may run in: every registered one, the current one first. */
  workspaces: WorkspaceInfo[];
  defaultWorkspaceId: string | null;
  onCreated: (created: StarterCreated) => void;
  onNotice: (text: string) => void;
  onClose: () => void;
}) {
  const [chiefModel, setChiefModel] = useState<string | null>(null);
  const [seats, setSeats] = useState<SpecialistSeat[]>(() => defaultSeats(harnesses));
  const [workspaceId, setWorkspaceId] = useState(defaultWorkspaceId ?? workspaces[0]?.id ?? "");
  const [saving, setSaving] = useState(false);
  // The server's refusal is said inside this dialog, not behind it in the page banner.
  const [notice, setNotice] = useState<string | null>(null);

  const chiefHarness = harnesses.find((h) => h.id === STARTER_CHIEF_HARNESS) ?? null;
  const editing = editingHarnesses(harnesses);
  const takers = new Set(seats.map((seat) => seat.role));
  const next = nextRole(seats);
  const { models, error: modelsError } = useHarnessModels([STARTER_CHIEF_HARNESS, ...seats.map((seat) => seat.harnessId)], workspaceId);

  // A project opened while this dialog was up becomes the default (the list it was built from grew).
  useEffect(() => {
    if (workspaceId === "" && workspaces[0]) setWorkspaceId(workspaces[0].id);
  }, [workspaceId, workspaces]);

  const setSeat = (role: SpecialistRole, patch: Partial<SpecialistSeat>) => setSeats((current) => current.map((seat) => (seat.role === role ? { ...seat, ...patch } : seat)));
  const changeRole = (from: SpecialistRole, to: SpecialistRole) => setSeats((current) => current.map((seat) => (seat.role === from ? { ...seat, role: to } : seat)));
  const drop = (role: SpecialistRole) => setSeats((current) => current.filter((seat) => seat.role !== role));
  const add = () => {
    const role = nextRole(seats);
    const harness = editing[0];
    if (!role || !harness) return;
    // The new row goes on the next harness the earlier rows do not use yet, so a suggestion is never a repeat.
    const unused = editing.find((h) => !seats.some((seat) => seat.harnessId === h.id)) ?? harness;
    setSeats([...seats, { role, harnessId: unused.id, model: null, permissionMode: null }]);
  };
  // A harness switch takes another catalog with it: its model and mode must not be sent as this one's.
  const chooseHarness = (role: SpecialistRole, harnessId: string) => setSeat(role, { harnessId, model: null, permissionMode: null });

  const canCreate = workspaceId !== "" && chiefHarness !== null && !saving;

  const create = async () => {
    if (!canCreate) return;
    setSaving(true);
    const plan = starterPlan({ chiefModel, seats });
    const made: string[] = [];
    try {
      for (const bot of plan.bots) {
        const saved = await createBot({ name: bot.name, harnessId: bot.harnessId, model: bot.model, permissionMode: bot.permissionMode, role: bot.role, instructions: bot.instructions, ...(bot.dispatcher === true ? { dispatcher: true as const } : {}) });
        made.push(saved.id);
      }
      // The room ranks its members in the plan's order and the chief leads: it is the one a bare message reaches.
      const members = plan.bots.map((bot, rank) => ({ botId: made[rank] as string, handle: bot.handle, rank, canLead: true, consultable: true, consultants: [] }));
      const chief = made[0] as string;
      const snapshot = await createRoom({ name: plan.roomName, topic: null, workspaceId, members, leadBotId: chief });
      onCreated({ roomId: snapshot.room.id, botIds: made });
      onClose();
    } catch (e) {
      // A half-made template is not something to leave behind: take back the bots this form already created.
      await Promise.all(made.map((id) => deleteBot(id).catch(() => undefined)));
      const text = errorText(e);
      const cleaned = made.length > 0 ? ` — the ${made.length} bot${made.length === 1 ? "" : "s"} already made ${made.length === 1 ? "was" : "were"} removed` : "";
      setNotice(`${text}${cleaned}`);
      onNotice(`${text}${cleaned}`);
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog title="Set up a starter team" onClose={onClose} className="bot-editor-dialog">
      <div className="board-form">
        <div className="form-card">
          <div className="form-row starter-seat-head">
            <span className="form-row-text">
              <span className="form-label">{STARTER_CHIEF_NAME}</span>
              <span className="form-desc">It leads the team, and every message with no @mention goes to it.</span>
            </span>
            <span className="form-control">
              <span className="board-static">
                {chiefHarness?.displayName ?? "Awui"} · {capabilityWords(chiefHarness, null) ?? "not installed"}
              </span>
            </span>
          </div>
          <SeatModel label={`${STARTER_CHIEF_NAME} model`} models={models[STARTER_CHIEF_HARNESS] ?? []} value={chiefModel} onChange={setChiefModel} />
        </div>

        <section className="form-section" aria-labelledby="starter-specialists-head">
          <h3 id="starter-specialists-head">Specialists</h3>
          <p className="form-note">Up to three, each on any installed harness that can edit. These are suggestions: change the harness, model, or permission mode, or drop a row.</p>
          {seats.length === 0 ? <p className="form-empty">None: this team is the chief alone.</p> : null}
          <ol className="starter-seats" aria-label="Specialists">
            {seats.map((seat) => {
              const name = ROLE_NAMES[seat.role];
              const harness = harnesses.find((h) => h.id === seat.harnessId) ?? null;
              return (
                <li key={seat.role} className="form-card starter-seat" data-testid="starter-seat" data-role={seat.role}>
                  <div className="form-row starter-seat-head">
                    <span className="form-row-text">
                      <span className="form-label">{name}</span>
                      <span className="form-desc" data-testid="starter-seat-words">
                        {seatWords(seat, harnesses) ?? "No harness chosen"}
                      </span>
                    </span>
                    <span className="form-control">
                      <span className="board-role-presets" role="group" aria-label={`Role for ${name}`}>
                        {SPECIALIST_ROLES.map((role) => (
                          <button key={role} type="button" className="board-role-preset" aria-pressed={seat.role === role} disabled={role !== seat.role && takers.has(role)} title={role !== seat.role && takers.has(role) ? "Another specialist has this role" : undefined} onClick={() => changeRole(seat.role, role)}>
                            {role}
                          </button>
                        ))}
                      </span>
                      <button type="button" className="ghost-icon" aria-label={`Drop ${name}`} title={`Drop ${name}`} onClick={() => drop(seat.role)}>
                        <IconX size={13} />
                      </button>
                    </span>
                  </div>
                  <FormRow label="Harness" desc="The agent that runs this bot.">
                    <Select
                      label={`Harness for ${name}`}
                      value={seat.harnessId}
                      onChange={(id) => chooseHarness(seat.role, id)}
                      options={editing.map((h) => ({ value: h.id, label: h.displayName, hint: h.version ?? "", dot: `var(--harness-${h.id}, var(--muted))` }))}
                    />
                  </FormRow>
                  <SeatModel label={`Model for ${name}`} models={models[seat.harnessId] ?? []} value={seat.model} onChange={(model) => setSeat(seat.role, { model })} />
                  {harness?.capabilities.supportsPermissionMode ? (
                    <FormRow label="Permission mode" desc="The harness's own mode id, checked when the bot runs.">
                      <input className="input" type="text" value={seat.permissionMode ?? ""} aria-label={`Permission mode for ${name}`} placeholder="Harness default" onChange={(e) => setSeat(seat.role, { permissionMode: e.target.value.trim() === "" ? null : e.target.value })} />
                    </FormRow>
                  ) : null}
                </li>
              );
            })}
          </ol>
          {next !== null && seats.length < MAX_SPECIALISTS && editing.length > 0 ? (
            <button type="button" className="btn btn-small btn-ghost" onClick={add}>
              <IconPlus size={13} /> Add specialist
            </button>
          ) : null}
          {editing.length === 0 ? <p className="form-empty">No harness that can edit is installed, so this team starts with the chief alone.</p> : null}
        </section>

        <div className="form-card">
          <FormRow label="Room" desc="The team's room: it opens with the chief as its lead and the specialists as members.">
            <span className="board-static">{STARTER_ROOM_NAME}</span>
          </FormRow>
          <FormRow label="Project" desc={workspaces.length === 0 ? "Open a project first: a room runs its bots in one." : "The folder the room's bots work in."}>
            {workspaces.length > 0 ? <Select label="Team project" value={workspaceId} onChange={setWorkspaceId} options={workspaces.map((w) => ({ value: w.id, label: w.name, hint: w.path }))} /> : null}
          </FormRow>
        </div>
        {modelsError ? <p className="form-note">{modelsError}</p> : null}
        {chiefHarness === null ? <p className="room-warning">The Awui harness is not installed, so its chief of staff cannot be made.</p> : null}
      </div>
      {notice ? (
        <p className="room-warning" role="alert">
          {notice}
        </p>
      ) : null}
      <div className="board-actions">
        <button type="button" className="btn btn-ghost" onClick={onClose}>
          Cancel
        </button>
        <button type="button" className="btn btn-primary" disabled={!canCreate} onClick={() => void create()}>
          Create starter team
        </button>
      </div>
    </Dialog>
  );
}

/** One model row: the harness's own list, with its default as the first choice (a bot with none uses that). */
function SeatModel({ label, models, value, onChange }: { label: string; models: ModelInfo[]; value: string | null; onChange: (model: string | null) => void }) {
  return (
    <FormRow label="Model" desc="Picked from the harness's own list; the first choice is the harness default.">
      <Select
        label={label}
        value={value ?? ""}
        onChange={(key) => onChange(key === "" ? null : key)}
        options={[{ value: "", label: "Harness default" }, ...models.map((model) => ({ value: model.key, label: model.name, hint: model.key }))]}
      />
    </FormRow>
  );
}

/**
 * The models each harness lists for this project, fetched once per harness and project. A form of two or three
 * seats asks only for the harnesses it uses, so a form that suggests Fake and Fake B never spawns the others.
 */
function useHarnessModels(ids: readonly string[], workspaceId: string): { models: Record<string, ModelInfo[]>; error: string | null } {
  const [models, setModels] = useState<Record<string, ModelInfo[]>>({});
  const [error, setError] = useState<string | null>(null);
  const asked = useRef(new Set<string>());
  const key = ids.join(",");
  useEffect(() => {
    if (workspaceId === "") return;
    for (const id of key.split(",")) {
      if (id === "") continue;
      const ask = `${id}\u0000${workspaceId}`;
      if (asked.current.has(ask)) continue;
      asked.current.add(ask);
      void api<{ models: ModelInfo[] }>(`/api/harnesses/${encodeURIComponent(id)}/models?workspaceId=${encodeURIComponent(workspaceId)}`)
        .then((answer) => setModels((current) => ({ ...current, [id]: answer.models })))
        .catch((e: unknown) => {
          // A refused catalog is asked again only when the harness or the project changes.
          asked.current.delete(ask);
          setError(errorText(e));
        });
    }
    // The set of harnesses is the key; re-asking the same harness for the same project is what this avoids.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, workspaceId]);
  return { models, error };
}
