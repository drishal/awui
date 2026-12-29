// Under Settings → Agents: Lineups (a name for which model and level each agent runs on) and Recipes (worker plans kept
// to draft from again). Both are plain lists on the native server, so a server without them shows neither. Switching a
// lineup opens what it would change under its row first, and Apply saves those agents through the bot routes, each save
// a version the bot editor can restore. Deleting offers Undo, which puts the same one back.
import { useEffect, useState } from "react";
import type { BotProfile } from "../../shared/protocol.js";
import { lineupChanges, lineupLine, lineupOf, recipeLine, seatWords, type Lineup, type Recipe } from "../../shared/lineups.js";
import { ApiError, api, errorText } from "../api.js";
import { patchBot } from "../rooms.js";
import { IconUndo, IconX } from "../icons.js";
import { Collapse } from "./Collapse.js";

type Kind = "lineups" | "recipes";
const at = (kind: Kind, id: string) => `/api/${kind}/${encodeURIComponent(id)}`;

export function AgentShelf({ bots, editable, onChanged }: { bots: BotProfile[]; editable: boolean; onChanged: () => void }) {
  const [lineups, setLineups] = useState<Lineup[] | null>(null);
  const [recipes, setRecipes] = useState<Recipe[] | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [gone, setGone] = useState<{ kind: Kind; id: string; name: string; item: Lineup | Recipe } | null>(null);

  const load = async () => {
    try {
      const [kept, plans] = await Promise.all([api<Lineup[]>("/api/lineups"), api<Recipe[]>("/api/recipes")]);
      setLineups(kept);
      setRecipes(plans);
    } catch (e) {
      // The Node server keeps neither list.
      if (!(e instanceof ApiError && e.status === 404)) setError(errorText(e));
    }
  };
  useEffect(() => void load(), []);

  const act = async (run: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await run();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
      await load();
    }
  };
  const remove = (kind: Kind, item: Lineup | Recipe, title: string) =>
    void act(async () => {
      await api(at(kind, item.id), { method: "DELETE" });
      setGone({ kind, id: item.id, name: title, item });
    });
  const undo = () =>
    void act(async () => {
      if (!gone) return;
      await api(at(gone.kind, gone.id), { method: "PUT", body: gone.item });
      setGone(null);
    });
  const next = lineupOf(name, bots);
  const replacing = lineups?.some((one) => one.id === next.id);
  const save = () =>
    void act(async () => {
      await api(at("lineups", next.id), { method: "PUT", body: next });
      setName("");
      setGone(null);
    });
  const apply = (lineup: Lineup) =>
    void act(async () => {
      const changes = lineupChanges(lineup, bots);
      const refused: string[] = [];
      // One agent in a running room must not keep the rest from switching.
      for (const { bot, to } of changes) {
        await patchBot(bot.id, { model: to.model, thinkingLevel: to.thinkingLevel, ...(bot.revision === undefined ? {} : { baseRevision: bot.revision }) }).catch((e) => refused.push(`${bot.name}: ${errorText(e)}`));
      }
      onChanged();
      if (refused.length) throw new Error(`Switched ${changes.length - refused.length} of ${changes.length}. ${refused.join(" ")}`);
      setOpen(null);
    });

  const undoLine = (kind: Kind) =>
    gone?.kind === kind ? (
      <span className="theme-library-undo" role="status">
        Deleted “{gone.name}”.
        <button type="button" className="btn btn-small btn-ghost" disabled={busy} onClick={undo}>
          <IconUndo size={14} /> Undo
        </button>
      </span>
    ) : null;
  const words = (title: string, line: string) => (
    <span className="agent-text">
      <span className="agent-name">{title}</span>
      <span className="agent-line" title={line}>{line}</span>
    </span>
  );
  const drop = (kind: Kind, item: Lineup | Recipe, title: string) => (
    <button type="button" className="ghost-icon" aria-label={`Delete ${title}`} disabled={!editable || busy} onClick={() => remove(kind, item, title)}>
      <IconX size={14} />
    </button>
  );

  if (!lineups || !recipes) return error ? <p className="notice notice-error" role="alert">{error}</p> : null;
  return (
    <>
      <span className="form-row-text agent-shelf-head">
        <span className="form-label">Lineups</span>
        <span className="form-desc">A name for the model and level each agent runs on now. Switching shows what changes first.</span>
      </span>
      {lineups.length > 0 ? (
        <ul className="agent-list" aria-label="Lineups">
          {lineups.map((lineup) => {
            const changes = lineupChanges(lineup, bots);
            const shown = open === lineup.id && changes.length > 0;
            return (
              <li className="agent-row role-row" key={lineup.id}>
                <div className="agent-row-head">
                  {words(lineup.name, lineupLine(lineup, bots))}
                  <button type="button" className={`btn btn-small${shown ? " is-on" : ""}`} aria-label={`Switch to ${lineup.name}`} aria-expanded={shown} disabled={!editable || busy || changes.length === 0} onClick={() => setOpen(shown ? null : lineup.id)}>
                    Switch
                  </button>
                  {drop("lineups", lineup, lineup.name)}
                </div>
                <Collapse open={shown}>
                  <div className="lineup-preview" role="group" aria-label={`What ${lineup.name} changes`}>
                    <ul>
                      {changes.map(({ bot, to }) => (
                        <li key={bot.id}>
                          <b>{bot.name}</b> {seatWords(bot)} → {seatWords(to)}
                        </li>
                      ))}
                    </ul>
                    <div className="role-actions">
                      <button type="button" className="btn btn-small btn-primary" disabled={busy} onClick={() => apply(lineup)}>
                        Apply
                      </button>
                      <button type="button" className="btn btn-small btn-ghost" disabled={busy} onClick={() => setOpen(null)}>
                        Cancel
                      </button>
                    </div>
                  </div>
                </Collapse>
              </li>
            );
          })}
        </ul>
      ) : null}
      <div className="role-actions lineup-save">
        <input
          className="input"
          aria-label="Lineup name"
          placeholder="Name this lineup"
          value={name}
          maxLength={64}
          disabled={!editable}
          onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter") return;
            e.preventDefault();
            // Replacing one takes the button, whose word says so.
            if (next.id && bots.length > 0 && !replacing && !busy) save();
          }}
        />
        <button type="button" className="btn btn-small settings-add" disabled={!editable || busy || !next.id || bots.length === 0} onClick={save}>
          {replacing ? "Replace lineup" : "Save as a lineup"}
        </button>
        {undoLine("lineups")}
      </div>
      <span className="form-row-text agent-shelf-head">
        <span className="form-label">Recipes</span>
        <span className="form-desc">Worker plans kept to use again. Ask an agent to keep a plan as a recipe, then to run it by name.</span>
      </span>
      {recipes.length > 0 ? (
        <ul className="agent-list recipe-list" aria-label="Recipes">
          {recipes.map((recipe) => (
            <li className="agent-row role-row" key={recipe.id}>
              <div className="agent-row-head">
                {words(recipe.title, recipeLine(recipe))}
                {drop("recipes", recipe, recipe.title)}
              </div>
            </li>
          ))}
        </ul>
      ) : gone?.kind === "recipes" ? null : (
        <p className="form-empty">None yet.</p>
      )}
      {undoLine("recipes")}
      {error ? <p className="notice notice-error" role="alert">{error}</p> : null}
    </>
  );
}
