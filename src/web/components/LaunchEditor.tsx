// One harness's launch in Settings → Agents, opened under its row: the program the server runs for it, the
// arguments every chat child gets, and the variables laid over the server's environment for it alone (discovery,
// model listing, session reads and every child). A value is write-only: a stored one shows as a masked field that
// says it is set, and a typed one is masked too. Only the machine running the server may change any of it (the
// server refuses another device), so elsewhere every field is read-only and says where to make the change.
import type { HarnessLaunchSettings } from "../../shared/protocol.js";
import { IconPlus, IconX } from "../icons.js";
import type { EnvRow, LaunchDraft } from "../launch-draft.js";

interface Props {
  name: string;
  /** The harness's own program name, what an empty command means. */
  defaultCommand: string;
  settings: HarnessLaunchSettings;
  draft: LaunchDraft;
  editable: boolean;
  issue: string | null;
  onChange: (draft: LaunchDraft) => void;
}

export function LaunchEditor({ name, defaultCommand, settings, draft, editable, issue, onChange }: Props) {
  const setRow = (i: number, change: Partial<EnvRow>) => onChange({ ...draft, env: draft.env.map((row, j) => (j === i ? { ...row, ...change } : row)) });
  return (
    <div className="launch-editor">
      <label className="launch-field">
        <span className="launch-label">Command</span>
        <input
          className="input"
          aria-label={`${name} command`}
          placeholder={defaultCommand}
          spellCheck={false}
          autoComplete="off"
          value={draft.command}
          disabled={!editable || settings.commandFromEnv !== null}
          onChange={(e) => onChange({ ...draft, command: e.target.value })}
        />
        <span className="launch-hint">
          {settings.commandFromEnv
            ? `${settings.commandFromEnv} is set in the server's environment, and it wins over this.`
            : `A path or a name on PATH; empty runs ${defaultCommand}. ~/ is your home folder.`}
        </span>
      </label>
      {settings.takesArgs ? (
        <label className="launch-field">
          <span className="launch-label">Arguments</span>
          <textarea
            className="input launch-mono"
            aria-label={`${name} arguments`}
            placeholder="One per line"
            rows={2}
            spellCheck={false}
            value={draft.args}
            disabled={!editable}
            onChange={(e) => onChange({ ...draft, args: e.target.value })}
          />
          <span className="launch-hint">Added to every chat's command line, one argument per line (an argument may hold spaces).</span>
        </label>
      ) : null}
      {settings.takesEnv ? (
        <div className="launch-field" role="group" aria-label={`${name} environment`}>
          <span className="launch-label">Environment</span>
          {draft.env.length > 0 ? (
            <ul className="launch-env">
              {draft.env.map((row, i) => (
                <li key={i} className="launch-env-row">
                  <input
                    className="input launch-mono"
                    aria-label={`Variable ${i + 1} name`}
                    placeholder="NAME"
                    spellCheck={false}
                    autoComplete="off"
                    value={row.name}
                    disabled={!editable}
                    // A stored value belongs to its name: renamed, the row asks for a value of its own.
                    onChange={(e) => setRow(i, { name: e.target.value, stored: false })}
                  />
                  <input
                    className="input launch-mono"
                    type="password"
                    aria-label={`Variable ${i + 1} value`}
                    placeholder={row.stored ? "Set (type to change)" : "Value"}
                    autoComplete="new-password"
                    spellCheck={false}
                    value={row.value}
                    disabled={!editable}
                    onChange={(e) => setRow(i, { value: e.target.value })}
                  />
                  <button
                    type="button"
                    className="ghost-icon"
                    aria-label={`Remove ${row.name.trim() || `variable ${i + 1}`}`}
                    disabled={!editable}
                    onClick={() => onChange({ ...draft, env: draft.env.filter((_, j) => j !== i) })}
                  >
                    <IconX size={14} />
                  </button>
                </li>
              ))}
            </ul>
          ) : null}
          <button type="button" className="btn btn-small settings-add" disabled={!editable} onClick={() => onChange({ ...draft, env: [...draft.env, { name: "", value: "", stored: false }] })}>
            <IconPlus size={12} /> Add a variable
          </button>
          <span className="launch-hint">
            Laid over the server's environment for {name} alone, and over a project's .envrc. A value is never shown again: leave it empty to keep it.
          </span>
        </div>
      ) : (
        <span className="launch-hint">{name} starts its gateway with the server's own environment, so it takes no variables here.</span>
      )}
      {issue ? (
        <span className="launch-issue" role="alert">
          {issue}
        </span>
      ) : null}
      {!editable ? <span className="launch-hint">Change these on the machine running the server: they are programs it runs.</span> : null}
    </div>
  );
}
