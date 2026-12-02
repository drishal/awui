// A bot's memory as its person reads it: plain text rows to edit, forget, and pin,
// every accepted change with Undo, and the global About you beside it. Rows are
// short by schema; credential-shaped text is refused with a reason that names the
// keychain. Forgetting is a delete here with Undo, never a model request.
import { useEffect, useState } from "react";
import type { AboutYou, BotMemory, MemoryChange } from "../../shared/protocol.js";
import { errorText } from "../api.js";
import { applyMemoryRow, fetchAboutYou, fetchBotMemory, fetchMemoryChanges, saveAboutYou, undoMemoryChange } from "../rooms.js";
import { FormRow } from "./FormRow.js";

type Section = "rule" | "preference" | "worklog";

const SECTION_LABEL: Record<Section, string> = { rule: "Rules", preference: "Preferences", worklog: "Work log" };
const SECTIONS: Section[] = ["rule", "preference", "worklog"];
const listOf = (kind: Section): keyof BotMemory => (kind === "rule" ? "rules" : kind === "preference" ? "preferences" : "worklog");

function changeWords(change: MemoryChange): string {
  const label = change.kind === "add" ? "Added" : change.kind === "delete" ? "Forgot" : change.kind === "edit" ? "Edited" : change.kind === "pin" ? "Pinned" : "Imported";
  const where = change.kind === "import" ? "" : ` ${change.rowKind}`;
  const what = change.kind === "import" ? change.text : change.prevText && change.kind !== "add" ? change.prevText : change.text;
  return `${label}${where}: ${what.length > 80 ? `${what.slice(0, 79)}…` : what}`;
}

export function BotMemoryTab({ botId, onNotice }: { botId: string; onNotice: (text: string) => void }) {
  const [memory, setMemory] = useState<BotMemory | null>(null);
  const [changes, setChanges] = useState<MemoryChange[]>([]);
  const [about, setAbout] = useState<AboutYou | null>(null);
  const [aboutDraft, setAboutDraft] = useState<AboutYou>({ name: "", timezone: "", languages: "" });
  const [drafts, setDrafts] = useState<Record<Section, string>>({ rule: "", preference: "", worklog: "" });
  const [editing, setEditing] = useState<{ kind: Section; index: number; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [aboutNotice, setAboutNotice] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    setMemory(null);
    setChanges([]);
    setNotice(null);
    void fetchBotMemory(botId)
      .then((loaded) => {
        if (live) setMemory(loaded);
      })
      .catch((e: unknown) => {
        if (live) setNotice(errorText(e));
      });
    void fetchMemoryChanges(botId)
      .then((loaded) => {
        if (live) setChanges(loaded.changes);
      })
      .catch(() => undefined);
    void fetchAboutYou()
      .then((loaded) => {
        if (live) {
          setAbout(loaded);
          setAboutDraft(loaded);
        }
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [botId]);

  const fail = (e: unknown) => {
    const text = errorText(e);
    setNotice(text);
    onNotice(text);
  };

  const runOp = async (op: Parameters<typeof applyMemoryRow>[1]) => {
    setBusy(true);
    try {
      const result = await applyMemoryRow(botId, op);
      setMemory(result.memory);
      setChanges((current) => [result.change, ...current].slice(0, 20));
      setEditing(null);
    } catch (e: unknown) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  const undo = async (change: MemoryChange) => {
    setBusy(true);
    try {
      setMemory(await undoMemoryChange(botId, change.id));
      setChanges((await fetchMemoryChanges(botId)).changes);
    } catch (e: unknown) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  const saveAbout = async () => {
    setBusy(true);
    setAboutNotice(null);
    try {
      const saved = await saveAboutYou(aboutDraft);
      setAbout(saved);
      setAboutDraft(saved);
    } catch (e: unknown) {
      const text = errorText(e);
      setAboutNotice(text);
      onNotice(text);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="bot-memory">
      {SECTIONS.map((kind) => {
        const list = listOf(kind);
        const rows = memory?.[list] ?? [];
        return (
          <FormRow
            key={kind}
            label={SECTION_LABEL[kind]}
            desc={kind === "rule" ? "Short laws the bot follows; the injection cap never drops them." : kind === "preference" ? "How the bot answers. Pin one to promote it to Rules." : "Dated one-liners. Newest go first when the 6 KB cap bites; pin one to keep it."}
            stack
          >
            <ul className="bot-memory-rows" aria-label={`${SECTION_LABEL[kind]} rows`}>
              {rows.map((row, index) => (
                <li key={`${index}-${row}`} className="bot-memory-row">
                  {editing?.kind === kind && editing.index === index ? (
                    <>
                      <input className="input" aria-label={`Edit ${kind} ${index + 1}`} value={editing.text} maxLength={500} disabled={busy} onChange={(e) => setEditing({ ...editing, text: e.target.value })} />
                      <button type="button" className="btn btn-ghost btn-small" disabled={busy || !editing.text.trim()} onClick={() => void runOp({ op: "edit", kind, index, text: editing.text.trim() })}>
                        Save
                      </button>
                      <button type="button" className="btn btn-ghost btn-small" disabled={busy} onClick={() => setEditing(null)}>
                        Cancel
                      </button>
                    </>
                  ) : (
                    <>
                      <span className="bot-memory-text">{row}</span>
                      <button type="button" className="btn btn-ghost btn-small" aria-label={`Edit ${kind} ${index + 1}`} disabled={busy} onClick={() => setEditing({ kind, index, text: row })}>
                        Edit
                      </button>
                      {kind !== "rule" ? (
                        <button type="button" className="btn btn-ghost btn-small" aria-label={`Pin ${kind} ${index + 1} to Rules`} title="Promote to Rules, which the cap never drops" disabled={busy} onClick={() => void runOp({ op: "pin", kind, index })}>
                          Pin
                        </button>
                      ) : null}
                      <button type="button" className="btn btn-ghost btn-small" aria-label={`Forget ${kind} ${index + 1}`} title="Remove this row (Undo is in the change list below)" disabled={busy} onClick={() => void runOp({ op: "delete", kind, index })}>
                        Forget
                      </button>
                    </>
                  )}
                </li>
              ))}
            </ul>
            <div className="bot-memory-add">
              <input
                className="input"
                aria-label={`New ${kind}`}
                placeholder={kind === "worklog" ? "2026-12-02: decided X because Y" : `New ${kind.toLowerCase()}`}
                value={drafts[kind]}
                maxLength={500}
                disabled={busy}
                onChange={(e) => setDrafts({ ...drafts, [kind]: e.target.value })}
              />
              <button
                type="button"
                className="btn btn-ghost btn-small"
                disabled={busy || !drafts[kind].trim()}
                onClick={() => {
                  const text = drafts[kind].trim();
                  setDrafts({ ...drafts, [kind]: "" });
                  void runOp({ op: "add", kind, text });
                }}
              >
                Add
              </button>
            </div>
          </FormRow>
        );
      })}
      {notice ? (
        <p className="room-warning" role="alert">
          {notice}
        </p>
      ) : null}
      <FormRow label="Change list" desc="Every accepted change, each undoable once. A second Undo of the same change is refused.">
        {changes.length === 0 ? <span className="muted">No changes yet.</span> : null}
        <ul className="bot-memory-rows" aria-label="Memory changes">
          {changes.map((change) => (
            <li key={change.id} className="bot-memory-row">
              <span className="bot-memory-text">{changeWords(change)}</span>
              {!change.undone ? (
                <button type="button" className="btn btn-ghost btn-small" aria-label={`Undo: ${changeWords(change)}`} disabled={busy} onClick={() => void undo(change)}>
                  Undo
                </button>
              ) : (
                <span className="muted">undone</span>
              )}
            </li>
          ))}
        </ul>
      </FormRow>
      <FormRow label="About you" desc="Who the user is, for every bot's injection. Edited only by you here; no model path writes it.">
        <div className="bot-memory-add">
          <input className="input" aria-label="Your name" placeholder="Name" value={aboutDraft.name} maxLength={80} disabled={busy} onChange={(e) => setAboutDraft({ ...aboutDraft, name: e.target.value })} />
          <input className="input" aria-label="Time zone" placeholder="Time zone" value={aboutDraft.timezone} maxLength={64} disabled={busy} onChange={(e) => setAboutDraft({ ...aboutDraft, timezone: e.target.value })} />
          <input className="input" aria-label="Languages" placeholder="Languages" value={aboutDraft.languages} maxLength={200} disabled={busy} onChange={(e) => setAboutDraft({ ...aboutDraft, languages: e.target.value })} />
          <button type="button" className="btn btn-ghost btn-small" disabled={busy} onClick={() => void saveAbout()}>
            Save
          </button>
        </div>
        {aboutNotice ? (
          <p className="room-warning" role="alert">
            {aboutNotice}
          </p>
        ) : null}
        {about && !about.name && !about.timezone && !about.languages ? <span className="muted">Empty: nothing is injected for it.</span> : null}
      </FormRow>
    </div>
  );
}
