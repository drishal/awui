// Settings → Memory: the shared book's two config.yml values and its live disk
// counts. Web search and automatic capture are set in config.yml, not here.
import { useEffect, useState } from "react";
import type { MemoryStatus } from "../../shared/memory.js";
import { api, errorText } from "../api.js";
import { countWords } from "../memory.js";
import { FormRow } from "./FormRow.js";
import { Switch } from "./Switch.js";

/** `saved` is the settings as last saved: the server reads another book after a save, so its status is read again. */
export function MemorySettings({ enabled, dir, saved, editable, onChange, onOpen }: { enabled: boolean; dir: string; saved: unknown; editable: boolean; onChange: (change: { memoryEnabled?: boolean; memoryDir?: string }) => void; onOpen: () => void }) {
  const [status, setStatus] = useState<MemoryStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    api<MemoryStatus>("/api/memory/status").then((loaded) => { if (live) { setStatus(loaded); setError(null); } }).catch((e) => { if (live) setError(errorText(e)); });
    return () => { live = false; };
  }, [saved]);
  return <section className="form-section" id="settings-panel-memory" role="tabpanel" aria-labelledby="settings-memory">
    <h3 id="settings-memory">Memory</h3>
    <p className="form-note">The shared Markdown book: facts about you and your projects, kept on this machine. Turning it on enables keyword recall and the Memory screen. Web search and automatic capture are set in config.yml.</p>
    <div className="form-card">
      <FormRow row="memory-enabled" label="Use shared memory" desc={enabled ? "On: awui reads and recalls this book. The first note creates its folders." : "Off: no book is read or created. Saving is required after changing this."} toggle>
        <Switch label="Use shared memory" checked={enabled} disabled={!editable} onChange={(memoryEnabled) => onChange({ memoryEnabled })} />
      </FormRow>
      <FormRow row="memory-dir" label="Book folder" desc="Optional. Empty uses PI_MEMORY_DIR, then pi-book.json, then ~/.pi/agent/book. Changing it needs a Save." stack>
        <input className="input" aria-label="Memory book folder" value={dir} disabled={!editable} placeholder="~/.pi/agent/book" onChange={(e) => onChange({ memoryDir: e.target.value })} />
      </FormRow>
      <FormRow row="memory-open" label="Browse the book" desc="Chapters and appendices with search, editing, and reversible deletes.">
        <button type="button" className="btn btn-small" disabled={!status?.enabled} onClick={onOpen}>Open memory</button>
      </FormRow>
      <FormRow row="memory-status-path" label="Resolved path" desc="The folder the server reads now. Empty while memory is off." stack><span className="memory-settings-value">{status?.path || "Not active"}</span></FormRow>
      <FormRow row="memory-status-counts" label="Stored" desc={error ?? "Chapter and bullet counts from the book, not a second database."}>
        <span className="memory-settings-value">{status ? `${countWords(status.chapters, "chapter")} · ${countWords(status.notes, "note")} · ${countWords(status.appendices, "appendix")}` : "Loading…"}</span>
      </FormRow>
      {status?.oversized ? <p className="form-note">Skipped oversized chapters: {countWords(status.oversized, "chapter")}.</p> : null}
    </div>
  </section>;
}
