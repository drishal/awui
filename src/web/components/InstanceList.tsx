// Settings → Agents' instances: a built-in harness started again under a name of its own, on a folder of its own (a
// second Claude Code account, a Codex with another home). Each row is one instance (its base's mark, its name, the
// built-in it copies, Remove); the form under them adds one with the folder its sessions and sign-in live in. The list
// waits for a restart, since each instance is an adapter built at startup, and only the machine running the server
// may change it (like a launch, it is a program the server runs). Once running, its gear in the agent list above
// edits the rest of its launch. instance-draft.ts holds the rules.
import { useState } from "react";
import { INSTANCE_BASE_IDS, INSTANCE_FOLDER_VARS, type HarnessInstanceSettings, type HarnessStatus, type InstanceBaseId } from "../../shared/protocol.js";
import { IconPlus, IconX } from "../icons.js";
import { instanceIdFor } from "../instance-draft.js";
import { HarnessMark } from "./HarnessMark.js";
import { Select, agentOption } from "./Select.js";

interface Props {
  rows: HarnessInstanceSettings[];
  /** The running harnesses: the bases offered are the built-ins this server has, named as it names them. */
  harnesses: HarnessStatus[];
  /** The ids already taken (every harness's and every row's), so a new id is unique. */
  taken: string[];
  editable: boolean;
  issue: string | null;
  onChange: (rows: HarnessInstanceSettings[]) => void;
  /** A new instance, with the folder its launch starts with. */
  onAdd: (row: HarnessInstanceSettings, folder: string) => void;
}

export function InstanceList({ rows, harnesses, taken, editable, issue, onChange, onAdd }: Props) {
  const bases = INSTANCE_BASE_IDS.flatMap((id) => {
    const h = harnesses.find((s) => s.id === id);
    return h ? [{ id, name: h.displayName, harness: h }] : [];
  });
  const nameOf = (id: string) => bases.find((b) => b.id === id)?.name ?? id;
  const [of, setOf] = useState<InstanceBaseId | "">("");
  const [name, setName] = useState("");
  const [folder, setFolder] = useState("");
  const base = of || bases[0]?.id || "";
  if (bases.length === 0 && rows.length === 0) return null;

  const add = () => {
    if (!base || !name.trim() || !folder.trim()) return;
    onAdd({ id: instanceIdFor(base, name, taken), of: base, name: name.trim() }, folder);
    setName("");
    setFolder("");
  };

  return (
    <div className="instance-list">
      {rows.length > 0 ? (
        <ul className="instance-rows" aria-label="Instances">
          {rows.map((row, i) => (
            <li key={row.id} className="instance-row">
              <HarnessMark harness={row.of} size={18} className="instance-mark" />
              <input
                className="input"
                aria-label={`Instance ${i + 1} name`}
                value={row.name}
                maxLength={48}
                disabled={!editable}
                onChange={(e) => onChange(rows.map((r, j) => (j === i ? { ...r, name: e.target.value } : r)))}
              />
              <span className="instance-of">
                {nameOf(row.of)} · <span className="instance-id">{row.id}</span>
              </span>
              <button type="button" className="ghost-icon" aria-label={`Remove ${row.name.trim() || row.id}`} disabled={!editable} onClick={() => onChange(rows.filter((_, j) => j !== i))}>
                <IconX size={14} />
              </button>
            </li>
          ))}
        </ul>
      ) : null}
      {bases.length > 0 ? (
        <div className="instance-add" role="group" aria-label="Add an instance">
          <Select label="Harness to copy" value={base} disabled={!editable} options={bases.map((b) => agentOption(b.harness))} onChange={(value) => setOf(value as InstanceBaseId)} />
          <input className="input" aria-label="New instance name" placeholder={`${nameOf(base)} (work)`} value={name} maxLength={48} disabled={!editable} onChange={(e) => setName(e.target.value)} />
          <input
            className="input launch-mono"
            aria-label="New instance folder"
            placeholder={`${INSTANCE_FOLDER_VARS[base as InstanceBaseId] ?? "Folder"}: ~/.${base}-work`}
            spellCheck={false}
            autoComplete="off"
            value={folder}
            disabled={!editable}
            onChange={(e) => setFolder(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                add();
              }
            }}
          />
          <button type="button" className="btn btn-small settings-add" disabled={!editable || !name.trim() || !folder.trim()} onClick={add}>
            <IconPlus size={12} /> Add an instance
          </button>
        </div>
      ) : null}
      {issue ? (
        <span className="launch-issue" role="alert">
          {issue}
        </span>
      ) : null}
      {!editable ? <span className="launch-hint">Change these on the machine running the server: each one is a program it runs.</span> : null}
    </div>
  );
}
