// A bot profile's form: which harness runs it, which real model and thinking
// level that harness offers here, its instructions (sent on every invocation),
// its role label, and its accent (a row of swatches, not a list of token names). Capability-gated: a control appears only when
// the harness says it has one, and never with a fictional universal value. A bot is an agent, so the same form says how it is
// delegated to (when to use it, whether it writes, its own worktree, the caller's harness); Settings → Agents opens it too.
import { useEffect, useRef, useState } from "react";
import type { BotProfile, BotRevision, HarnessStatus, ModelInfo, WorkspaceInfo } from "../../shared/protocol.js";
import { revisionWords } from "../../shared/agents.js";
import { ago } from "../../shared/time-words.js";
import { BOARD_MAX_BOT_NAME_CHARS, BOARD_MAX_INSTRUCTIONS_CHARS, BOARD_MAX_ROLE_CHARS, HARNESS_ACCENTS } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { botRevisions, createBot, deleteBot, patchBot, restoreBotRevision } from "../rooms.js";
import { IconRefresh, IconX } from "../icons.js";
import { ConfirmButton } from "./ConfirmButton.js";
import { Dialog } from "./Dialog.js";
import { BotMemoryTab } from "./BotMemoryTab.js";
import { FormRow } from "./FormRow.js";
import { Select } from "./Select.js";
import { Switch } from "./Switch.js";
import { ModelPicker } from "./ModelPicker.js";

const ACCENTS: string[] = [...HARNESS_ACCENTS];

/**
 * Role presets: the label to start from, what kind of model the role wants, and
 * instructions to start from. They never pick a model — the harness's own
 * catalog and the user decide that; the hint only says what to look for. The
 * instruction texts follow the common multi-agent split (the plan's
 * lead/researcher/critic; MetaGPT's SOP roles; the gauntlet loop's rule that
 * the implementer never grades its own work and a critic judges evidence, not
 * claims).
 */
const ROLE_PRESETS = [
  {
    label: "lead",
    hint: "Lead — the room's default responder: the strongest reasoning model you have carries the answer.",
    instructions:
      "You lead this room: answer the user's request yourself, directly and completely — do not hand the whole job to someone else. When another member's expertise would change the answer, get their input once and weigh it; say what you kept, changed, or rejected and why. State your assumptions and what you actually checked.",
  },
  {
    label: "researcher",
    hint: "Researcher — gathers and checks facts: a strong model with web or search tools; a mid-tier one keeps it cheap.",
    instructions:
      "Gather evidence before you conclude: search and read the available sources, prefer primary ones, and keep notes on what each said. Answer with the facts you verified, cite or quote where they came from, and say plainly when evidence is missing, stale, or conflicting. Do not fill gaps with guesses.",
  },
  {
    label: "implementer",
    hint: "Implementer — executes the work: a fast, cheap model that is good with tools (edits, commands).",
    instructions:
      "Do the work precisely: make the smallest change that satisfies the request, use the project's own tools and checks to verify it, and report exactly what changed and what you verified. Don't broaden the task or refactor beyond it; if the request is ambiguous or blocked, say what you need instead of guessing.",
  },
  {
    label: "critic",
    hint: "Critic — challenges the result: a strong model from a different family than the lead, so it does not share the lead's blind spots.",
    instructions:
      "Audit the result as a hostile reviewer: name concrete defects — wrong facts, missing cases, unverified claims, real risks — each with why it matters and, where you can, the fix. Judge the evidence in front of you, never the author's confidence. If it holds up, say so in one line and stop; do not invent objections.",
  },
] as const;

export function BotEditor({
  bot,
  bots,
  harnesses,
  workspaces,
  defaultWorkspaceId,
  focus,
  onSaved,
  onDeleted,
  onNotice,
  onClose,
}: {
  /** null creates a profile; an existing one is edited in place. */
  bot: BotProfile | null;
  /** Every profile, so this bot can name preferred delegates (itself excluded). */
  bots: BotProfile[];
  harnesses: HarnessStatus[];
  workspaces: WorkspaceInfo[];
  /** Which project's model catalog to read when the caller knows one (the open room's). */
  defaultWorkspaceId: string | null;
  /** A section to bring into view on open: "budgets" is a hit budget's Raise budget. */
  focus?: "budgets" | null;
  onSaved: (bot: BotProfile) => void;
  onDeleted: (id: string) => void;
  onNotice: (text: string) => void;
  onClose: () => void;
}) {
  const [name, setName] = useState(bot?.name ?? "");
  const [harnessId, setHarnessId] = useState(bot?.harnessId ?? harnesses.find((h) => h.available)?.id ?? harnesses[0]?.id ?? "");
  const [workspaceId, setWorkspaceId] = useState(defaultWorkspaceId ?? workspaces[0]?.id ?? "");
  const [model, setModel] = useState<string | null>(bot?.model ?? null);
  const [thinkingLevel, setThinkingLevel] = useState(bot?.thinkingLevel ?? "");
  const [instructions, setInstructions] = useState(bot?.instructions ?? "");
  const [role, setRole] = useState(bot?.role ?? "");
  const [accent, setAccent] = useState(bot?.accent ?? "");
  const [permissionMode, setPermissionMode] = useState(bot?.permissionMode ?? "");
  // How a delegating chat uses this agent: read-only and in place unless the person says otherwise.
  const [route, setRoute] = useState(bot?.route ?? "");
  const [writes, setWrites] = useState(bot?.access === "write");
  const [ownWorktree, setOwnWorktree] = useState(bot?.isolation === "worktree");
  const [followCaller, setFollowCaller] = useState(bot?.followCaller ?? false);
  // Projects no longer open stay in the list: only the open ones are shown to tick.
  const [projects, setProjects] = useState<string[]>(bot?.projects ?? []);
  // Memory injection is on unless the person turns it off (the rollback); the size chip names its bytes.
  const [memoryEnabled, setMemoryEnabled] = useState(bot?.memoryEnabled ?? true);
  // Work-log lines may save without the card; rules and preferences always ask.
  const [autoAcceptWorklog, setAutoAcceptWorklog] = useState(bot?.autoAcceptWorklog ?? false);
  const [tone, setTone] = useState<BotProfile["tone"]>(bot?.tone ?? "plain");
  const [preferred, setPreferred] = useState<string[]>(bot?.preferredBotIds ?? []);
  // Spend caps, as typed: empty is no cap (null on the wire).
  const [maxCost, setMaxCost] = useState(bot?.maxCost !== null && bot?.maxCost !== undefined ? String(bot.maxCost) : "");
  const [maxInvocations, setMaxInvocations] = useState(bot?.maxInvocations !== null && bot?.maxInvocations !== undefined ? String(bot.maxInvocations) : "");
  const [models, setModels] = useState<ModelInfo[]>([]);
  // The harness's own default levels, for when no model is picked (the model's levels win when one is).
  const [harnessLevels, setHarnessLevels] = useState<string[]>([]);
  const [modelsError, setModelsError] = useState<string | null>(null);
  // A saved model the harness no longer lists: cleared on load, but said out loud.
  const [staleModel, setStaleModel] = useState<string | null>(null);
  const [loadingModels, setLoadingModels] = useState(false);
  const [saving, setSaving] = useState(false);
  const budgetsRef = useRef<HTMLDivElement>(null);
  // A hit budget's Raise budget opens this form at the caps: the person came here for one field, so it
  // is in view without scrolling, and it is the form's last card.
  useEffect(() => {
    if (focus === "budgets") budgetsRef.current?.scrollIntoView({ block: "nearest" });
  }, [focus]);
  // A refused profile (a name, a model, an id already in use) is said inside this dialog.
  const [notice, setNotice] = useState<string | null>(null);
  // The earlier versions the server keeps; a failed read just leaves the list out.
  const [revisions, setRevisions] = useState<BotRevision[]>([]);
  useEffect(() => {
    if (bot) void botRevisions(bot.id).then(setRevisions, () => setRevisions([]));
  }, [bot]);
  const restore = async (revision: number) => {
    if (!bot || saving) return;
    setSaving(true);
    try {
      onSaved(await restoreBotRevision(bot.id, revision, bot.revision));
      onClose();
    } catch (e) {
      setNotice(errorText(e));
      onNotice(errorText(e));
    } finally {
      setSaving(false);
    }
  };

  const harness = harnesses.find((h) => h.id === harnessId) ?? null;
  const chosenModel = models.find((m) => m.key === model) ?? null;
  // The levels the harness exposes: the chosen model's own, else the harness's defaults. Never invented values.
  const levels = chosenModel?.levels && chosenModel.levels.length > 0 ? chosenModel.levels : harnessLevels;

  const loadModels = async () => {
    if (!harnessId || !workspaceId) return;
    setLoadingModels(true);
    try {
      const { models: list, thinkingLevels } = await api<{ models: ModelInfo[]; thinkingLevels?: string[] }>(`/api/harnesses/${encodeURIComponent(harnessId)}/models?workspaceId=${encodeURIComponent(workspaceId)}`);
      setModels(list);
      setHarnessLevels(thinkingLevels ?? []);
      setModelsError(null);
    } catch (e) {
      setModels([]);
      setModelsError(errorText(e));
    } finally {
      setLoadingModels(false);
    }
  };
  // The catalog is per harness and workspace: switching either re-reads it.
  useEffect(() => {
    void loadModels();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [harnessId, workspaceId]);

  // A model from another catalog (or a harness switch) must not be sent as this one's.
  useEffect(() => {
    if (model !== null && models.length > 0 && !models.some((m) => m.key === model)) {
      setStaleModel(model);
      setModel(null);
    }
  }, [models, model]);

  // A level the harness no longer offers must not be sent as this bot's.
  useEffect(() => {
    if (thinkingLevel !== "" && levels.length > 0 && !levels.includes(thinkingLevel)) setThinkingLevel("");
  }, [levels, thinkingLevel]);

  const trimmedName = name.trim();
  const cost = maxCost.trim();
  const runs = maxInvocations.trim();
  const capsOk = (cost === "" || (Number.isFinite(Number(cost)) && Number(cost) >= 0)) && (runs === "" || (Number.isInteger(Number(runs)) && Number(runs) >= 0));
  const valid = trimmedName.length > 0 && trimmedName.length <= BOARD_MAX_BOT_NAME_CHARS && harnessId !== "" && capsOk;
  const thinking = thinkingLevel.trim();
  const permission = permissionMode.trim();

  const save = async () => {
    if (!valid || saving) return;
    setSaving(true);
    try {
      const body = {
        name: trimmedName,
        model,
        thinkingLevel: thinking === "" ? null : thinking,
        instructions,
        role: role.trim(),
        accent: accent === "" ? null : accent,
        permissionMode: permission === "" ? null : permission,
        memoryEnabled,
        autoAcceptWorklog,
        tone,
        preferredBotIds: preferred.filter((id) => id !== bot?.id && bots.some((b) => b.id === id)),
        maxCost: cost === "" ? null : Number(cost),
        maxInvocations: runs === "" ? null : Number(runs),
        route: route.trim(),
        access: writes ? ("write" as const) : ("read-only" as const),
        isolation: ownWorktree ? ("worktree" as const) : ("none" as const),
        followCaller,
        projects,
      };
      // The revision this form opened: a save over a newer one is refused with a reason, never merged blind.
      const saved = bot ? await patchBot(bot.id, { ...body, baseRevision: bot.revision }) : await createBot({ ...body, harnessId });
      onSaved(saved);
      onClose();
    } catch (e) {
      setNotice(errorText(e));
      onNotice(errorText(e));
    } finally {
      setSaving(false);
    }
  };

  // Only a bot whose harness can edit can host a delegated child: a read-only one would only answer 422,
  // so it is not offered as a delegate at all.
  const readOnlyHarness = (id: string) => harnesses.find((h) => h.id === id)?.capabilities.readOnlyHarness === true;
  const delegable = bots.filter((b) => b.id !== bot?.id && !readOnlyHarness(b.harnessId));
  const preset = ROLE_PRESETS.find((p) => p.label === role.trim().toLowerCase());
  const modelNote = modelsError ?? (staleModel ? `“${staleModel}” is not offered by ${harness?.displayName ?? harnessId} here, so it was cleared: pick another, or keep the harness default.` : null);

  return (
    <Dialog title={bot ? `Edit ${bot.name}` : "New bot"} onClose={onClose} className="bot-editor-dialog">
      <div className="board-form">
        <div className="form-card">
          <FormRow label="Name" desc="Also its @handle in a room, unless the room picks another." stack>
            <input className="input" type="text" value={name} maxLength={BOARD_MAX_BOT_NAME_CHARS} aria-label="Bot name" placeholder="e.g. reviewer" onChange={(e) => setName(e.target.value)} />
          </FormRow>
          {bot || !harness?.capabilities.supportsModelSelection ? (
            <FormRow label="Harness" desc={bot ? "A bot's harness cannot change; make a new bot instead." : "The agent that runs this bot."}>
              {bot ? (
                <span className="board-static">
                  <span className="harness-dot" style={{ ["--harness" as string]: `var(--harness-${bot.harnessId}, var(--muted))` }} aria-hidden="true" />
                  {harness?.displayName ?? bot.harnessId}
                </span>
              ) : (
                <Select
                  label="Harness"
                  value={harnessId}
                  onChange={setHarnessId}
                  options={harnesses.map((h) => ({
                    value: h.id,
                    label: h.displayName,
                    hint: h.available ? (h.version ?? "") : (h.reason ?? "not installed"),
                    disabled: !h.available,
                    dot: `var(--harness-${h.id}, var(--muted))`,
                  }))}
                />
              )}
            </FormRow>
          ) : null}
          {harness?.capabilities.supportsModelSelection ? (
            <FormRow label={bot ? "Model" : "Harness and model"} desc={modelNote ?? (model === null ? "The harness's own default, until you pick one." : "Picked from the harness's own list.")}>
              <ModelPicker
                models={models}
                current={model}
                harnessId={harnessId}
                disabled={loadingModels}
                onSelect={(key) => setModel(key)}
                onRefresh={loadModels}
                emptyLabel="Harness default"
                levels={harness?.capabilities.supportsThinkingLevel ? levels : []}
                thinking={thinkingLevel}
                onThinking={setThinkingLevel}
                {...(bot
                  ? {}
                  : {
                      triggerLabel: `${harness?.displayName ?? harnessId} · ${chosenModel?.name ?? "Harness default"}${thinking ? ` · ${thinking}` : ""}`,
                      header: (
                        <div className="board-harness-chips" role="group" aria-label="Harness">
                          {harnesses.map((h) => (
                            <button
                              key={h.id}
                              type="button"
                              className="board-harness-chip"
                              aria-pressed={h.id === harnessId}
                              disabled={!h.available}
                              title={h.available ? (h.version ?? h.displayName) : (h.reason ?? "not installed")}
                              onClick={() => setHarnessId(h.id)}
                            >
                              <span className="harness-dot" style={{ ["--harness" as string]: `var(--harness-${h.id}, var(--muted))` }} aria-hidden="true" />
                              {h.displayName}
                            </button>
                          ))}
                        </div>
                      ),
                    })}
              />
              {model !== null ? (
                <button type="button" className="ghost-icon" aria-label="Use the harness default" title="Use the harness default" onClick={() => setModel(null)}>
                  <IconX size={13} />
                </button>
              ) : null}
              <button type="button" className="ghost-icon" aria-label="Refresh models" title="Re-read this harness's models" onClick={() => void loadModels()}>
                <IconRefresh size={14} />
              </button>
            </FormRow>
          ) : null}
          {workspaces.length > 1 && harness?.capabilities.supportsModelSelection ? (
            <FormRow label="Models from" desc="The project whose model list to read; providers can differ per folder.">
              <Select label="Model catalog workspace" value={workspaceId} onChange={setWorkspaceId} options={workspaces.map((w) => ({ value: w.id, label: w.name, hint: w.path }))} />
            </FormRow>
          ) : null}
          {harness?.capabilities.supportsPermissionMode ? (
            <FormRow label="Permission mode" desc="The harness's own mode id, checked when the bot runs; a mode it refuses is reported.">
              <input className="input" type="text" value={permissionMode} aria-label="Permission mode" placeholder="Harness default" onChange={(e) => setPermissionMode(e.target.value)} />
            </FormRow>
          ) : null}
          {delegable.length > 0 ? (
            <FormRow label="Preferred delegates" desc="Bots this one asks first. list_profiles names them first, marked preferred (at most 8). A read-only bot is left out: it cannot host a delegated child.">
              <div role="group" aria-label="Preferred delegates">
                {delegable.map((b) => (
                  <label key={b.id} className="bot-preferred-check">
                    <input
                      type="checkbox"
                      checked={preferred.includes(b.id)}
                      onChange={(e) => setPreferred((current) => e.target.checked ? [...current, b.id] : current.filter((id) => id !== b.id))}
                    />
                    {b.name}
                  </label>
                ))}
              </div>
            </FormRow>
          ) : null}
        </div>

        <div className="form-card" role="group" aria-label="Delegation">
          <FormRow label="When to use" desc="The sentence a delegating agent reads to pick this one. Empty uses its role, else its name." stack>
            <textarea className="input" value={route} maxLength={2_000} rows={2} aria-label="When to use" placeholder="e.g. A consequential design choice needs a careful second opinion." onChange={(e) => setRoute(e.target.value)} />
          </FormRow>
          <FormRow label="May change files" desc="Off: delegated work is read-only, on a harness that can enforce it." toggle>
            <Switch label="May change files" checked={writes} onChange={setWrites} />
          </FormRow>
          <FormRow label="Own worktree" desc="Delegated work runs in its own git checkout, so its edits never land in yours." toggle>
            <Switch label="Own worktree" checked={ownWorktree} onChange={setOwnWorktree} />
          </FormRow>
          <FormRow label="Run on the caller's harness" desc="Delegated, it runs on the asking chat's harness and default model instead of its own seat." toggle>
            <Switch label="Run on the caller's harness" checked={followCaller} onChange={setFollowCaller} />
          </FormRow>
          {workspaces.length > 0 ? (
            <FormRow label="Offered in" desc="The projects where delegating chats are offered it. None ticked: every project.">
              <div role="group" aria-label="Offered in">
                {workspaces.map((w) => (
                  <label key={w.id} className="bot-preferred-check">
                    <input type="checkbox" checked={projects.includes(w.id)} onChange={(e) => setProjects((current) => e.target.checked ? [...current, w.id] : current.filter((id) => id !== w.id))} />
                    {w.name}
                  </label>
                ))}
              </div>
            </FormRow>
          ) : null}
        </div>

        <div className="form-card" ref={budgetsRef}>
          <FormRow label="Daily dollar cap" desc="USD this bot's work may cost in a UTC day, across rooms and delegations. Empty is no cap; only priced harnesses count.">
            <input className="input" type="number" min={0} step="0.01" value={maxCost} aria-label="Daily dollar cap" placeholder="No cap" aria-invalid={!capsOk} onChange={(e) => setMaxCost(e.target.value)} />
          </FormRow>
          <FormRow label="Daily runs cap" desc="Runs (room turns plus delegated tasks) in a UTC day. Empty is no cap; this is what stops an unpriced harness.">
            <input className="input" type="number" min={0} step={1} value={maxInvocations} aria-label="Daily runs cap" placeholder="No cap" aria-invalid={!capsOk} onChange={(e) => setMaxInvocations(e.target.value)} />
          </FormRow>
        </div>

        <div className="form-card">
          <FormRow label="Memory" desc="Rules, preferences, and a work log, injected with every message on every harness. Off returns to today's behavior.">
            <span className="board-static" aria-label={bot?.memoryBytes ? `Memory ${(bot.memoryBytes / 1024).toFixed(1)} kilobytes` : "Memory empty"}>
              Memory · {bot?.memoryBytes ? `${(bot.memoryBytes / 1024).toFixed(1)} KB` : "empty"}
            </span>
            <Switch label="Inject memory with every message" checked={memoryEnabled} onChange={setMemoryEnabled} />
            <Switch label="Auto-accept work-log lines" checked={autoAcceptWorklog} onChange={setAutoAcceptWorklog} />
            <span className="muted">Work-log lines the bot proposes save at once; rules and preferences always ask on a Remember this? card.</span>
          </FormRow>
          {bot ? <BotMemoryTab botId={bot.id} onNotice={onNotice} /> : <span className="muted">Save the bot first, then its memory rows live here.</span>}
        </div>
        <div className="form-card">
          <FormRow label="Role" desc={preset?.hint ?? "A label for you; routing follows @mentions, never the role. A preset also fills in its instructions."} stack>
            <div className="board-role-row">
              <div className="board-role-presets" role="group" aria-label="Role presets">
                {ROLE_PRESETS.map((p) => (
                  <button
                    key={p.label}
                    type="button"
                    className="board-role-preset"
                    aria-pressed={role.trim().toLowerCase() === p.label}
                    title={p.instructions}
                    onClick={() => {
                      setRole(p.label);
                      // Fill the instructions from the preset, but never over text the user wrote:
                      // an empty field, or one still holding another preset's words, may be replaced.
                      setInstructions((previous) => {
                        const trimmed = previous.trim();
                        const untouched = trimmed === "" || ROLE_PRESETS.some((q) => q.instructions.trim() === trimmed);
                        return untouched ? p.instructions : previous;
                      });
                    }}
                  >
                    {p.label}
                  </button>
                ))}
              </div>
              <input className="input board-role-input" type="text" value={role} maxLength={BOARD_MAX_ROLE_CHARS} aria-label="Role" placeholder="or your own" onChange={(e) => setRole(e.target.value)} />
            </div>
          </FormRow>
          <FormRow label="Accent" desc="Its dot in the room and on its replies.">
            <div className="board-swatches" role="radiogroup" aria-label="Accent">
              {[{ value: "", label: "Theme default" }, ...ACCENTS.map((token) => ({ value: token, label: token }))].map((swatch) => (
                <button
                  key={swatch.value || "default"}
                  type="button"
                  role="radio"
                  aria-checked={accent === swatch.value}
                  aria-label={swatch.label}
                  title={swatch.label}
                  className={`board-swatch${swatch.value === "" ? " is-default" : ""}`}
                  style={swatch.value ? ({ "--swatch": `var(--${swatch.value})` } as React.CSSProperties) : undefined}
                  onClick={() => setAccent(swatch.value)}
                />
              ))}
            </div>
          </FormRow>
          <FormRow label="Tone" desc="How the bot's own text reads. Plain adds nothing; Warm and Terse add one line to what it is sent. Chrome stays as it is.">
            <div className="board-role-presets" role="group" aria-label="Tone presets">
              {(
                [
                  { value: "plain", label: "Plain", hint: "The default: nothing is added." },
                  { value: "warm", label: "Warm", hint: "Greet, summarize, ask one clear question when ambiguous." },
                  { value: "terse", label: "Terse", hint: "The fewest words that carry the meaning." },
                ] as const
              ).map((preset) => (
                <button
                  key={preset.value}
                  type="button"
                  className="board-role-preset"
                  aria-pressed={tone === preset.value}
                  title={preset.hint}
                  onClick={() => setTone(preset.value)}
                >
                  {preset.label}
                </button>
              ))}
            </div>
          </FormRow>
          <FormRow label="Instructions" desc="Sent with every message the bot answers (harnesses have no shared system prompt), so a room's history cannot erase them." stack>
            <textarea
              className="input"
              value={instructions}
              maxLength={BOARD_MAX_INSTRUCTIONS_CHARS}
              rows={6}
              aria-label="Instructions"
              placeholder="How this bot should work in a room…"
              onChange={(e) => setInstructions(e.target.value)}
            />
          </FormRow>
        </div>
        {revisions.length > 0 ? (
          <div className="form-card">
            <FormRow label="Earlier versions" desc="Restore puts one back as a new version, so a restore can be undone the same way." stack>
              <ul className="bot-memory-rows" aria-label="Earlier versions">
                {revisions.map((r) => (
                  <li key={r.revision} className="bot-memory-row">
                    <span className="bot-memory-text">
                      Version {r.revision} · {ago(r.updatedAt)} · <span className="muted">{revisionWords(r.changed)}</span>
                    </span>
                    <button type="button" className="btn btn-ghost btn-small" aria-label={`Restore version ${r.revision}`} disabled={saving} onClick={() => void restore(r.revision)}>
                      Restore
                    </button>
                  </li>
                ))}
              </ul>
            </FormRow>
          </div>
        ) : null}
      </div>
      {notice ? (
        <p className="room-warning" role="alert">
          {notice}
        </p>
      ) : null}
      <div className="board-actions">
        {bot ? (
          <ConfirmButton
            label={`Delete ${bot.name}`}
            confirmLabel="Delete?"
            className="btn btn-small btn-ghost board-delete"
            danger
            onConfirm={() => {
              void deleteBot(bot.id)
                .then(() => {
                  onDeleted(bot.id);
                  onClose();
                })
                .catch((e: unknown) => {
                  setNotice(errorText(e));
                  onNotice(errorText(e));
                });
            }}
          />
        ) : null}
        <button type="button" className="btn btn-ghost" onClick={onClose}>
          Cancel
        </button>
        <button type="button" className="btn btn-primary" disabled={!valid || saving} onClick={() => void save()}>
          {bot ? "Save bot" : "Create bot"}
        </button>
      </div>
    </Dialog>
  );
}
