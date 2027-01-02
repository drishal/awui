// The shared memory book as a person reads and edits it: chapters on the left,
// Markdown in place on the right, a debounced server search, and every destructive
// note change paired with Undo. Book text is untrusted and goes only through Markdown.
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import type { MemoryChangeView, MemoryChapterText, MemoryList, MemoryNoteResult, MemoryUndoResult } from "../../shared/memory.js";
import type { MemoryNoteBody } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { IconChevronDown, IconChevronLeft, IconChevronRight, IconPlus, IconSearch } from "../icons.js";
import { countWords, filterMemory, memoryChangeWords, memoryDocumentRows, memoryGroups, memoryHitGroups, memoryQuery, type MemoryChapterGroup, type MemoryViewScope } from "../memory.js";
import type { ToastInput } from "../toast-stack.js";
import { Collapse } from "./Collapse.js";
import { ComboInput } from "./ComboInput.js";
import { Dialog } from "./Dialog.js";
import { Markdown } from "./Markdown.js";
import { Segmented } from "./Segmented.js";
import { Select } from "./Select.js";

const SCOPES: Array<{ value: MemoryViewScope; label: string }> = [
  { value: "all", label: "All" },
  { value: "user", label: "You" },
  { value: "project", label: "This project" },
  { value: "appendices", label: "Appendices" },
];

type EditState = { rel: string; section: string; old: string; text: string; error?: string };
type AddState = { scope: "user" | "project"; project: string; chapter: string; section: string; text: string; error?: string };

async function note(body: MemoryNoteBody): Promise<MemoryNoteResult> {
  return api<MemoryNoteResult>("/api/memory/notes", { body });
}

function ChapterButton({ chapter, active, onOpen }: { chapter: MemoryChapterGroup; active: boolean; onOpen: (chapter: MemoryChapterGroup) => void }) {
  return (
    <button type="button" className={`memory-chapter${active ? " is-active" : ""}`} aria-current={active ? "page" : undefined} title={`${chapter.appendix ? "Appendix · " : ""}${chapter.title}`} onClick={() => onOpen(chapter)}>
      <span className="memory-chapter-name">{chapter.appendix ? "Appendix · " : ""}{chapter.title}</span>
      <span className="memory-chapter-meta">{chapter.appendix ? chapter.summary : `${countWords(chapter.notes, "note")}${chapter.summary ? ` · ${chapter.summary}` : ""}`}</span>
    </button>
  );
}

export function MemoryDialog({ at, onClose, onToast }: { /** The open chat or workspace as the project route's query; null on a page with neither. */ at: string | null; onClose: () => void; onToast: (input: ToastInput) => void }) {
  const [scope, setScope] = useState<MemoryViewScope>("all");
  /** The book's id for the open project, from its git remote. */
  const [project, setProject] = useState<string | undefined>();
  useEffect(() => {
    let live = true;
    if (at) api<{ project: string }>(`/api/memory/project?${at}`).then((found) => { if (live) setProject(found.project || undefined); }).catch(() => undefined);
    return () => { live = false; };
  }, [at]);
  const [query, setQuery] = useState("");
  const [list, setList] = useState<MemoryList | null>(null);
  const [allChapters, setAllChapters] = useState<MemoryList["chapters"]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<MemoryChapterGroup | null>(null);
  const [document, setDocument] = useState<MemoryChapterText | null>(null);
  const [documentError, setDocumentError] = useState<string | null>(null);
  const [openGroups, setOpenGroups] = useState<Set<string>>(new Set(["you"]));
  const [openSections, setOpenSections] = useState<Set<string>>(new Set());
  const [editing, setEditing] = useState<EditState | null>(null);
  const [adding, setAdding] = useState<AddState | null>(null);
  const [changes, setChanges] = useState<MemoryChangeView[]>([]);
  const [changesOpen, setChangesOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const request = useRef(0);
  const selectedRequest = useRef(0);
  const docScroller = useRef<HTMLDivElement>(null);

  const load = useCallback(async (showLoading = true) => {
    const serial = ++request.current;
    if (showLoading) setLoading(true);
    setError(null);
    const params = new URLSearchParams(Object.entries(memoryQuery(scope, project, query)).filter((entry): entry is [string, string] => entry[1] !== undefined));
    try {
      const next = await api<MemoryList>(`/api/memory?${params}`);
      if (serial === request.current) setList(filterMemory(next, scope));
    } catch (e) {
      if (serial === request.current) setError(errorText(e));
    } finally {
      if (serial === request.current) setLoading(false);
    }
  }, [scope, project, query]);

  // A short pause avoids a search per key. The request serial, not just aborting,
  // prevents an older answered search from replacing the newest one.
  useEffect(() => {
    const timer = window.setTimeout(() => void load(), query.trim().length >= 2 ? 220 : 0);
    return () => window.clearTimeout(timer);
  }, [load, query]);

  const loadChanges = useCallback(async () => {
    try { setChanges((await api<{ changes: MemoryChangeView[] }>("/api/memory/changes")).changes); } catch { /* the main read carries the error */ }
  }, []);
  useEffect(() => { void loadChanges(); }, [loadChanges]);
  useEffect(() => {
    let live = true;
    api<MemoryList>("/api/memory").then((next) => { if (live) setAllChapters(next.chapters); }).catch(() => undefined);
    return () => { live = false; };
  }, []);

  const openChapter = useCallback(async (chapter: MemoryChapterGroup, section?: string) => {
    const serial = ++selectedRequest.current;
    setSelected(chapter);
    setEditing(null);
    setAdding(null);
    setDocument(null);
    setDocumentError(null);
    try {
      const doc = await api<MemoryChapterText>(`/api/memory/chapter?rel=${encodeURIComponent(chapter.rel)}`);
      if (serial !== selectedRequest.current) return;
      setDocument(doc);
      const headings = memoryDocumentRows(doc.text).map((s) => s.heading);
      setOpenSections(new Set(section ? [section] : headings.slice(0, 1)));
      if (section) window.requestAnimationFrame(() => {
        const heading = docScroller.current?.querySelector<HTMLElement>(`[data-memory-section="${CSS.escape(section)}"]`);
        docScroller.current?.scrollTo({ top: heading?.offsetTop ?? 0 });
      });
    } catch (e) {
      if (serial === selectedRequest.current) setDocumentError(errorText(e));
    }
  }, []);

  const afterChange = useCallback(async (result: MemoryNoteResult, toast: string) => {
    if (result.undo) {
      const change: MemoryChangeView = result.undo;
      onToast({ key: `memory-${change.id}`, text: toast, ms: 8000, kind: "undo", action: { label: "Undo", run: () => void undo(change).catch(() => undefined) } });
    }
    await Promise.all([load(false), loadChanges()]);
    const all = await api<MemoryList>("/api/memory").catch(() => null);
    if (all) setAllChapters(all.chapters);
    if (selected && result.rel === selected.rel) {
      const doc = await api<MemoryChapterText>(`/api/memory/chapter?rel=${encodeURIComponent(result.rel)}`).catch(() => null);
      if (doc && selectedRequest.current > 0 && result.rel === selected.rel) setDocument(doc);
    }
  }, [load, loadChanges, onToast, selected]);

  const apply = async (body: MemoryNoteBody, toast: string): Promise<MemoryNoteResult> => {
    setBusy(true);
    try {
      const result = await note(body);
      if (!result.ok) return result;
      await afterChange(result, toast);
      return result;
    } finally { setBusy(false); }
  };

  async function undo(change: MemoryChangeView) {
    setBusy(true);
    try {
      const result = await api<MemoryUndoResult>(`/api/memory/changes/${encodeURIComponent(change.id)}/undo`, { method: "POST", body: {} });
      setChanges((current) => current.map((c) => c.id === change.id ? result.state : c));
      onToast({ key: `memory-undo-${change.id}`, text: "Memory change undone.", ms: 4000, kind: "ok" });
      if (selected && result.rel === selected.rel && result.text !== null) setDocument({ rel: result.rel, text: result.text, hash: "" });
      await load(false);
    } catch (e) { onToast({ key: "memory-undo-error", text: errorText(e), ms: 8000, kind: "warn" }); }
    finally { setBusy(false); }
  }

  const remove = async (old: string) => {
    if (!document) return;
    const result = await apply({ op: "delete", rel: document.rel, old }, "Memory note deleted.").catch((e) => { onToast({ key: "memory-error", text: errorText(e), ms: 8000, kind: "warn" }); return null; });
    if (result && !result.ok) onToast({ key: "memory-refused", text: result.note, ms: 8000, kind: "warn" });
  };

  const saveEdit = async () => {
    if (!editing) return;
    const result = await apply({ op: "update", rel: editing.rel, old: editing.old, text: editing.text }, "Memory note updated.").catch((e) => { setEditing({ ...editing, error: errorText(e) }); return null; });
    if (!result) return;
    if (!result.ok) setEditing({ ...editing, error: result.note });
    else setEditing(null);
  };

  const addNote = async () => {
    if (!adding) return;
    const body: MemoryNoteBody = { op: "add", scope: adding.scope, ...(adding.scope === "project" ? { project: adding.project } : {}), chapter: adding.chapter.trim(), section: adding.section.trim(), text: adding.text.trim() };
    const result = await apply(body, "Memory note added.").catch((e) => { setAdding({ ...adding, error: errorText(e) }); return null; });
    if (!result) return;
    if (!result.ok) { setAdding({ ...adding, error: result.note }); return; }
    await openChapter({ rel: result.rel, title: adding.chapter, summary: "", notes: 1, appendix: false }, adding.section.trim() || "Notes");
  };

  const groups = useMemo(() => memoryGroups(list ?? { chapters: [], appendices: [] }), [list]);
  const hitGroups = useMemo(() => memoryHitGroups(list ?? { chapters: [], appendices: [] }), [list]);
  useEffect(() => {
    // A new project scope must not leave its chapter group shut after the previous filter hid it.
    setOpenGroups((current) => new Set([...current, ...groups.projects.map((group) => `project-${group.id}`)]));
  }, [groups.projects.map((group) => group.id).join("\0")]);
  const searching = query.trim().length >= 2;
  const chapters = allChapters;
  const chapterChoices = useMemo(() => (adding ? chapters.filter((c) => c.scope === adding.scope && (adding.scope === "user" || c.project === adding.project)) : []), [chapters, adding]);
  const toggleGroup = (id: string) => setOpenGroups((current) => { const next = new Set(current); if (next.has(id)) next.delete(id); else next.add(id); return next; });
  const editKey = (e: KeyboardEvent<HTMLInputElement>, save: () => void, cancel: () => void) => {
    if (e.key === "Escape") { e.preventDefault(); cancel(); }
    else if (e.key === "Enter") { e.preventDefault(); save(); }
  };

  const projectGroup = (id: string, title: string, rows: MemoryChapterGroup[]) => (
    <section className="memory-group" key={id}>
      <button type="button" className="memory-group-head" aria-expanded={openGroups.has(id)} aria-controls={`memory-group-${id}`} onClick={() => toggleGroup(id)}>
        <IconChevronRight size={13} className="fold-chevron" />
        <span>{title}</span>
        <span className="memory-group-count">{countWords(rows.length, "chapter")}</span>
      </button>
      <div id={`memory-group-${id}`}>
        <Collapse open={openGroups.has(id)} unfurl fill>
          <div className="memory-group-list">{rows.map((chapter) => <ChapterButton key={chapter.rel} chapter={chapter} active={selected?.rel === chapter.rel} onOpen={(c) => void openChapter(c)} />)}</div>
        </Collapse>
      </div>
    </section>
  );

  return (
    <Dialog title="Memory" onClose={onClose} className="memory-dialog" closeLocked={busy}>
      <div className="memory-toolbar">
        <Segmented label="Memory scope" value={scope} options={SCOPES} onChange={setScope} className="memory-scope" />
        <label className="memory-search"><IconSearch size={13} /><input type="search" aria-label="Search memory" placeholder="Search memory" value={query} onChange={(e) => setQuery(e.target.value)} /></label>
        <button type="button" className="btn btn-small" onClick={() => { setAdding({ scope: scope === "user" || !project ? "user" : "project", project: project ?? "", chapter: "notes", section: "Notes", text: "" }); setEditing(null); }}><IconPlus size={13} /> Add note</button>
      </div>
      <div className={`memory-layout${selected ? " has-document" : ""}`}>
        <aside className="memory-index" aria-label="Memory chapters">
          {loading ? <p className="memory-state" role="status">Loading memory…</p> : error ? <p className="memory-state memory-error" role="alert">{error}</p> : null}
          {!loading && !error && searching ? (
            <div className="memory-hits">
              <p className="memory-state">{list?.hits?.length ? countWords(list.hits.length, "hit") : "No matches"}</p>
              {hitGroups.map((group) => (
                <section className="memory-hit-group" key={group.rel}>
                  <h3>{group.title}</h3>
                  {group.sections.map((hit, i) => <button type="button" className="memory-hit" key={`${hit.section}-${i}`} onClick={() => { const c = [...chapters.map((c) => ({ rel: c.rel, title: c.title, summary: c.summary, notes: c.notes, appendix: false })), ...(list?.appendices ?? []).map((a) => ({ rel: a.rel, title: a.summary, summary: a.date, notes: 0, appendix: true }))].find((c) => c.rel === hit.rel); if (c) void openChapter(c, hit.section || undefined); }}><span className="memory-hit-section">{hit.section || "Document"}</span><Markdown text={hit.text} /></button>)}
                </section>
              ))}
            </div>
          ) : null}
          {!loading && !error && !searching ? (
            <>
              {projectGroup("you", "You", groups.you)}
              {groups.projects.map((group) => projectGroup(`project-${group.id}`, group.id.split("-").at(-1) ?? group.id, group.chapters))}
              {!groups.you.length && !groups.projects.length ? <p className="memory-state">Nothing here yet. Add a note to start the book.</p> : null}
            </>
          ) : null}
        </aside>
        <section className="memory-reader" aria-label="Memory document">
          {selected ? <>
            <header className="memory-reader-head">
              <button type="button" className="memory-back" onClick={() => { setSelected(null); setDocument(null); }}><IconChevronLeft size={13} /> All chapters</button>
              <span>{selected.title}</span>
            </header>
            <div className="memory-document-scroll" ref={docScroller}>
            {documentError ? <p className="memory-state memory-error" role="alert">{documentError}</p> : !document && !adding ? <p className="memory-state" role="status">Loading chapter…</p> : null}
            {document ? memoryDocumentRows(document.text).map((section) => <section className="memory-note-section" data-memory-section={section.heading} key={section.heading}>
              <button type="button" className="memory-section-head" aria-expanded={openSections.has(section.heading)} onClick={() => setOpenSections((current) => { const next = new Set(current); if (next.has(section.heading)) next.delete(section.heading); else next.add(section.heading); return next; })}>
                <IconChevronDown size={13} className={`fold-chevron${!openSections.has(section.heading) ? " is-folded" : ""}`} /><span>{section.heading}</span><span className="memory-group-count">{section.rows.length ? countWords(section.rows.length, "note") : ""}</span>
              </button>
              <Collapse open={openSections.has(section.heading)} unfurl fill>
                <div className="memory-section-body">
                  {section.rows.length ? <ul className="memory-note-rows" aria-label={`${section.heading} notes`}>{section.rows.map((row) => { const edit = editing?.old === row.note && editing?.section === section.heading && editing?.rel === document.rel ? editing : null; return <li className="memory-note-row" key={`${section.heading}-${row.key}`}>
                    {edit ? <div className="memory-edit"><input className="input" aria-label={`Edit note ${row.label}`} value={edit.text} disabled={busy} autoFocus onChange={(e) => setEditing((current) => current ? { ...current, text: e.target.value } : current)} onKeyDown={(e) => editKey(e, () => void saveEdit(), () => setEditing(null))} /><div className="memory-note-actions"><button type="button" className="btn btn-small btn-ghost" disabled={busy} onClick={() => setEditing(null)}>Cancel</button><button type="button" className="btn btn-small btn-primary" disabled={busy || !edit.text.trim()} onClick={() => void saveEdit()}>Save</button></div>{edit.error ? <p className="memory-error" role="alert">{edit.error}</p> : null}</div> : <>
                      <div className="memory-note-text-view"><Markdown text={`- ${row.note ?? row.label}`} /></div>
                      <div className="memory-row-actions"><button type="button" className="btn btn-small btn-ghost" aria-label={`Edit note ${row.label}`} disabled={busy} onClick={() => setEditing({ rel: document.rel, section: section.heading, old: row.note ?? row.label, text: row.note ?? row.label })}>Edit</button><button type="button" className="btn btn-small btn-ghost memory-delete" aria-label={`Delete note ${row.label}`} disabled={busy} onClick={() => void remove(row.note ?? row.label)}>Delete</button></div>
                    </>}
                  </li>; })}</ul> : <Markdown text={section.text} />}
                </div>
              </Collapse>
            </section>) : null}
            </div>
          </> : <div className="memory-empty"><p>Choose a chapter to read it here.</p><p className="muted">Search from 2 characters. A hit opens its section.</p>{adding ? <button type="button" className="btn btn-small" onClick={() => setAdding(null)}>Cancel Add note</button> : null}</div>}
          {adding ? <form className="memory-note-form" onSubmit={(e) => { e.preventDefault(); void addNote(); }}>
            <h3>Add note</h3>
            <div className="memory-note-fields"><div className="memory-note-field"><span>Scope</span><Select label="Note scope" value={adding.scope} wide options={[{ value: "user", label: "You" }, ...(project ? [{ value: "project", label: `This project (${project})` }] : [])]} onChange={(value) => setAdding({ ...adding, scope: value as "user" | "project", chapter: "notes" })} /></div><div className="memory-note-field"><span>Chapter</span><ComboInput aria-label="Note chapter" menuLabel="Chapters" value={adding.chapter} options={chapterChoices.map((c) => ({ value: c.chapter, label: c.chapter }))} onChange={(chapter) => setAdding({ ...adding, chapter })} /></div><label><span>Section</span><input className="input" aria-label="Note section" value={adding.section} onChange={(e) => setAdding({ ...adding, section: e.target.value })} /></label></div>
            <textarea className="input memory-note-text" aria-label="Note text" rows={5} placeholder="A useful fact, not a credential" value={adding.text} onChange={(e) => setAdding({ ...adding, text: e.target.value })} />
            {adding.error ? <p className="memory-error" role="alert">{adding.error}</p> : null}
            <div className="memory-note-actions"><button type="button" className="btn btn-small btn-ghost" onClick={() => setAdding(null)}>Cancel</button><button type="submit" className="btn btn-small btn-primary" disabled={busy || !adding.chapter.trim() || !adding.text.trim()}>Save note</button></div>
          </form> : null}
        </section>
      </div>
      <footer className="memory-changes">
        <button type="button" className="memory-changes-head" aria-expanded={changesOpen} onClick={() => setChangesOpen((open) => !open)}><IconChevronRight size={13} className="fold-chevron" /><span>Recent changes</span><span className="memory-group-count">{countWords(changes.length, "change")}</span></button>
        <Collapse open={changesOpen}><ul className="memory-change-list" aria-label="Recent memory changes">{changes.length === 0 ? <li className="muted">No changes yet.</li> : changes.map((change) => <li className="memory-change-row" key={change.id}><span>{memoryChangeWords(change)}</span>{!change.undone ? <button type="button" className="btn btn-small btn-ghost" disabled={busy} aria-label={`Undo ${memoryChangeWords(change)}`} onClick={() => void undo(change)}>Undo</button> : <span className="muted">Undone</span>}</li>)}</ul></Collapse>
      </footer>
    </Dialog>
  );
}
