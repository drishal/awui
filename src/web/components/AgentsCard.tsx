// Settings → Agents' one list of agents: Team bots, delegation roles, shared profiles and start presets are one record
// now (shared/agents.ts), so this card lists /api/bots and edits a row in the bot editor itself. Each change saves at
// once through the bot routes, never through the Settings form's Save, which is why it keeps its own list and error.
// Add starters creates the four specialists that are missing, each on the caller's harness until the person picks one.
import { useEffect, useState } from "react";
import type { BotProfile, HarnessStatus, WorkspaceInfo } from "../../shared/protocol.js";
import { agentNameOf, agentSlug } from "../../shared/agents.js";
import { missingStarters } from "../../shared/starter-roles.js";
import { errorText } from "../api.js";
import { createBot, fetchBots } from "../rooms.js";
import { IconSettings } from "../icons.js";
import { AgentShelf } from "./AgentShelf.js";
import { BotEditor } from "./BotEditor.js";
import { HarnessMark } from "./HarnessMark.js";

/** What a row says under the name: when to use it, then how it runs when delegated. */
export function agentLine(bot: BotProfile, workspaces: readonly WorkspaceInfo[] = []): string {
  const route = bot.route?.trim() || bot.role.trim() || "No route yet: delegating agents see its name";
  // A project no longer open is still counted, by its id, so the line never claims fewer than it holds.
  const projects = bot.projects?.length ? `only in ${bot.projects.map((id) => workspaces.find((w) => w.id === id)?.name ?? "a closed project").join(", ")}` : null;
  const how = [bot.access === "write" ? "may change files" : "read-only", bot.isolation === "worktree" ? "own worktree" : null, bot.followCaller ? "caller's harness" : null, projects];
  return `${route} · ${how.filter(Boolean).join(" · ")}`;
}

export function AgentsCard({ harnesses, workspaces, workspaceId, editable, onChanged }: { harnesses: HarnessStatus[]; workspaces: WorkspaceInfo[]; workspaceId: string | null; editable: boolean; onChanged?: () => void }) {
  const [bots, setBots] = useState<BotProfile[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState<{ bot: BotProfile | null } | null>(null);
  const [adding, setAdding] = useState(false);

  const load = async () => {
    try {
      setBots(await fetchBots());
      setError(null);
    } catch (e) {
      setError(errorText(e));
    }
  };
  useEffect(() => void load(), []);
  const changed = () => {
    void load();
    onChanged?.();
  };

  const starters = missingStarters((bots ?? []).map((bot) => agentSlug(bot.name)));
  const startHarness = harnesses.find((h) => h.available)?.id ?? harnesses[0]?.id ?? "";
  const addStarters = async () => {
    setAdding(true);
    try {
      for (const role of starters) {
        await createBot({ name: agentNameOf(role.id), harnessId: startHarness, instructions: role.prompt ?? "", route: role.route ?? "", access: role.access, isolation: role.isolation, followCaller: true });
      }
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setAdding(false);
      changed();
    }
  };

  return (
    <div className="role-list">
      {bots && bots.length > 0 ? (
        <ol className="agent-list" aria-label="Agents">
          {bots.map((bot) => (
            <li className="agent-row role-row" key={bot.id}>
              <div className="agent-row-head">
                <HarnessMark harness={bot.harnessId} size={18} className="agent-mark" />
                <span className="agent-text">
                  <span className="agent-name">{bot.name}</span>
                  <span className="agent-line" title={agentLine(bot, workspaces)}>{agentLine(bot, workspaces)}</span>
                </span>
                <button type="button" className="ghost-icon agent-launch" aria-label={`Edit ${bot.name}`} title="Seat, instructions and delegation" disabled={!editable} onClick={() => setEditing({ bot })}>
                  <IconSettings size={14} />
                </button>
              </div>
            </li>
          ))}
        </ol>
      ) : bots ? (
        <p className="form-empty">None yet.</p>
      ) : null}
      {error ? <p className="notice notice-error" role="alert">{error}</p> : null}
      <div className="role-actions">
        <button type="button" className="btn btn-small settings-add" disabled={!editable || !startHarness} onClick={() => setEditing({ bot: null })}>
          New agent
        </button>
        <button type="button" className="btn btn-small settings-add" disabled={!editable || adding || !bots || starters.length === 0 || !startHarness} title={starters.length === 0 ? "Explorer, oracle, designer and fixer are all here" : starters.map((role) => agentNameOf(role.id)).join(", ")} onClick={() => void addStarters()}>
          Add starters
        </button>
      </div>
      {bots ? <AgentShelf bots={bots} editable={editable} onChanged={changed} /> : null}
      {editing ? (
        <BotEditor
          bot={editing.bot}
          bots={bots ?? []}
          harnesses={harnesses}
          workspaces={workspaces}
          defaultWorkspaceId={workspaceId}
          onSaved={changed}
          onDeleted={changed}
          onNotice={setError}
          onClose={() => setEditing(null)}
        />
      ) : null}
    </div>
  );
}
