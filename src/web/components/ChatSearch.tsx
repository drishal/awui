// Browse and search every native session: metadata is cheap to browse; transcript search is an explicit,
// bounded server read. No second session store, no harness starts, never treat unavailable content as a miss.
import { useEffect, useMemo, useRef, useState } from "react";
import type { ChatSearch as SearchResult, ChatSearchHit, ChatSearchResult, HarnessStatus, ProjectSession, SessionsOverview, WorkspaceInfo } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { harnessColor } from "../harness-colors.js";
import { IconCheck, IconSearch, IconTerminal, IconWarning } from "../icons.js";
import { ago } from "../turns.js";
import { Dialog } from "./Dialog.js";
import { HarnessMark } from "./HarnessMark.js";
import { Select } from "./Select.js";
import { Segmented } from "./Segmented.js";
import { isModKey } from "../shortcuts.js";

const KIND_LABEL: Record<ChatSearchHit["kind"], string> = { title: "Title", prompt: "You", answer: "Reply", tool: "Tool" };

type Mode = "metadata" | "everything" | "messages";
interface BrowserResult extends ChatSearchResult { contentAvailable?: boolean }

function Marked({ text, ranges }: { text: string; ranges: Array<[number, number]> }) {
  if (ranges.length === 0) return <>{text}</>;
  const parts: React.ReactNode[] = [];
  let at = 0;
  for (const [start, end] of ranges) {
    if (start < at || start >= end) continue;
    if (start > at) parts.push(text.slice(at, start));
    parts.push(<mark key={`${start}-${end}`}>{text.slice(start, end)}</mark>);
    at = end;
  }
  if (at < text.length) parts.push(text.slice(at));
  return <>{parts}</>;
}

function ResultTitle({ result, metadata = false }: { result: ChatSearchResult; metadata?: boolean }) {
  const named = result.hits.find((h) => h.kind === "title");
  return <span className="chat-result-title">{metadata ? result.session.title || "New chat" : named ? <Marked text={named.snippet} ranges={named.ranges} /> : result.session.title || "New chat"}</span>;
}

function Hit({ hit }: { hit: ChatSearchHit }) {
  return <div className={`chat-hit chat-hit-${hit.kind}`}>
    <span className="chat-hit-kind">{hit.kind === "tool" ? <IconTerminal size={11} /> : null}{KIND_LABEL[hit.kind]}</span>
    {hit.turn !== null ? <span className="chat-hit-turn">#{hit.turn}</span> : null}
    <span className="chat-hit-text"><Marked text={hit.snippet} ranges={hit.ranges} /></span>
  </div>;
}

function stateLabel(s: ProjectSession): string {
  if (s.asking) return "Needs you";
  if (s.archived) return "Archived";
  if (s.settled) return "Settled";
  if ((s.snoozedUntil ?? 0) > Date.now()) return "Snoozed";
  if (s.status && s.status !== "idle" && s.status !== "error") return "Working";
  return "Recent";
}

function BrowserFilters({ harnesses, overview, harness, project, status, age, set }: {
  harnesses: HarnessStatus[];
  overview: SessionsOverview;
  harness: string;
  project: string;
  status: string;
  age: string;
  set: (part: "harness" | "project" | "status" | "age", value: string) => void;
}) {
  return <div className="session-browser-filters">
    <Select label="Filter by harness" value={harness} onChange={(v) => set("harness", v)} options={[{ value: "", label: "All harnesses" }, ...harnesses.map((h) => ({ value: h.id, label: h.displayName }))]} />
    <Select label="Filter by project" value={project} onChange={(v) => set("project", v)} options={[{ value: "", label: "All projects" }, ...overview.workspaces.map((w) => ({ value: w.id, label: w.name }))]} />
    <Select label="Filter by status" value={status} onChange={(v) => set("status", v)} options={[["all", "Any state"], ["needs", "Needs you"], ["working", "Working"], ["settled", "Settled"], ["snoozed", "Snoozed"], ["archived", "Archived"]].map(([value, label]: string[]) => ({ value: value as string, label: label as string }))} />
    <Select label="Filter by age" value={age} onChange={(v) => set("age", v)} options={[["all", "Any age"], ["today", "Today"], ["week", "Past 7 days"], ["month", "Past 30 days"], ["older", "Older than today"]].map(([value, label]: string[]) => ({ value: value as string, label: label as string }))} />
  </div>;
}

export function ChatSearch({
  harnesses,
  initialQuery = "",
  overview: supplied,
  onOpen,
  onClose,
}: {
  harnesses: HarnessStatus[];
  initialQuery?: string;
  /** The already-fetched overview saves empty Browse from rescanning every transcript. */
  overview?: SessionsOverview;
  onOpen: (result: ChatSearchResult, word: string, workspace: WorkspaceInfo | undefined, newTab?: boolean) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState(initialQuery);
  const [mode, setMode] = useState<Mode>("everything");
  const [harness, setHarness] = useState("");
  const [project, setProject] = useState("");
  const [status, setStatus] = useState("all");
  const [age, setAge] = useState("all");
  const [result, setResult] = useState<{ key: string; data: SearchResult } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [active, setActive] = useState(0);
  const [overview, setOverview] = useState<SessionsOverview>(supplied ?? { workspaces: [], sessions: [], errors: [] });
  const list = useRef<HTMLDivElement>(null);
  const seq = useRef(0);
  const q = query.trim();
  const key = `${mode}\0${harness}\0${project}\0${status}\0${age}\0${q}`;

  useEffect(() => {
    if (supplied) { setOverview(supplied); return; }
    void api<SessionsOverview>("/api/sessions").then(setOverview).catch(() => undefined);
  }, [supplied]);

  useEffect(() => {
    setActive(0);
    const mine = ++seq.current;
    // Results from a previous scope are never eligible for keyboard opening.
    if (q.length < 2 && mode === "messages") { setResult(null); setError(null); setBusy(false); return; }
    setBusy(true);
    const timer = window.setTimeout(() => {
      const filters = new URLSearchParams({ ...(harness ? { harnessId: harness } : {}), ...(project ? { workspaceId: project } : {}), ...(status !== "all" ? { status } : {}), ...(age !== "all" ? { age } : {}) });
      const url = mode === "metadata" ? `/api/sessions/browse?${filters}${q ? `&q=${encodeURIComponent(q)}` : ""}` : `/api/sessions/${mode === "messages" ? "search" : "browse"}?${mode === "everything" ? filters : `q=${encodeURIComponent(q)}&${filters}`}${mode === "everything" && q ? `&q=${encodeURIComponent(q)}` : ""}`;
      // Metadata goes through the server so status/age share exactly the full-text route's semantics.
    // Metadata needs no transcript; content uses the same native reader and honest unavailable counts.
    api<SearchResult>(url).then((data) => {
      if (mine !== seq.current) return;
      setResult({ key, data }); setError(null); setBusy(false);
    }).catch((e: unknown) => { if (mine !== seq.current) return; setError(errorText(e)); setBusy(false); });
    }, mode === "metadata" ? 0 : 220);
    return () => window.clearTimeout(timer);
  }, [key, mode, overview, harnesses, harness, project, status, age, q]);

  const stale = result !== null && result.key !== key;
  const actionable = result !== null && result.key === key && !busy;
  // Whether text changed, no keyboard/pointer can open a different session than the one just shown.
  const results = (stale ? [] : (result?.data.results ?? [])) as BrowserResult[];
  const projects = useMemo(() => new Map((result?.data.workspaces ?? overview.workspaces).map((w) => [w.id, w.name])), [result, overview]);
  const word = useMemo(() => [...q.split(/\s+/)].sort((a, b) => b.length - a.length)[0] ?? q, [q]);
  const pick = (r: ChatSearchResult, newTab = false) => { onOpen(r, mode === "metadata" ? "" : word, result?.data.workspaces.find((w) => w.id === r.session.workspaceId) ?? overview.workspaces.find((w) => w.id === r.session.workspaceId), newTab); onClose(); };
  const data = result?.data;
  const unavailable = (data?.titularOnly ?? 0) + (data?.failed ?? 0);
  const state = error ?? (() => {
    if (mode !== "metadata" && q.length < 2) return mode === "everything" ? "Browse sessions, or type two characters to search their content." : "Type two characters or more. Browse metadata to look through sessions without reading transcripts.";
    if (busy || stale) return "Searching only the sessions this harness allows";
    if (results.length > 0) return mode === "metadata" ? `${results.length}${data?.truncated ? "+" : ""} sessions, newest first` : `${results.length}${data?.truncated ? "+" : ""} results${unavailable > 0 ? `; ${unavailable} transcript${unavailable === 1 ? "" : "s"} unavailable` : ""}`;
    if (data?.total) return unavailable > 0 ? `No matches in readable content; ${unavailable} transcript${unavailable === 1 ? "" : "s"} were unavailable` : "No matching sessions";
    return mode === "metadata" ? "No matching sessions" : "Type two characters to search";
  })();

  useEffect(() => { list.current?.querySelector<HTMLElement>(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" }); }, [active]);

  return <Dialog title="Browse sessions" onClose={onClose} className="chat-search-dialog">
    <label className="model-search chat-search-box">
      <IconSearch size={15} />
      <input className="chat-search-input" type="search" autoFocus aria-label="Search sessions" placeholder="Search sessions, projects, or harnesses" value={query} onChange={(e) => setQuery(e.target.value)} onKeyDown={(e) => {
        if (e.key === "Escape") { e.preventDefault(); onClose(); }
        else if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); setActive((i) => Math.max(0, Math.min(results.length - 1, i + (e.key === "ArrowDown" ? 1 : -1)))); }
        else if (e.key === "Enter" && actionable) { const r = results[active]; if (r) { e.preventDefault(); pick(r, isModKey(e)); } }
      }} />
    </label>
    <Segmented label="Search scope" value={mode} options={[{ value: "metadata", label: "Metadata", title: "Titles, projects, and harnesses; no transcript reads" }, { value: "everything", label: "Everything", title: "Metadata and readable session content" }, { value: "messages", label: "Messages", title: "Readable prompts, replies, and tool targets" }]} onChange={setMode} />
    <BrowserFilters harnesses={harnesses} overview={overview} harness={harness} project={project} status={status} age={age} set={(part, value) => ({ harness: setHarness, project: setProject, status: setStatus, age: setAge })[part](value)} />
    <p className={`search-status${unavailable > 0 ? " has-unavailable" : ""}`} role="status">{state}</p>
    <div className={`chat-search-results${stale ? " is-stale" : ""}`} ref={list} role="listbox" aria-label="Sessions found">
      {results.map((r, i) => <div key={r.session.id} role="option" aria-selected={i === active} aria-label={`${r.session.title || "New chat"}, ${projects.get(r.session.workspaceId) ?? ""}, ${harnesses.find((h) => h.id === r.session.harnessId)?.displayName ?? r.session.harnessId}`} data-index={i} className={`chat-result${i === active ? " is-active" : ""}`} style={harnessColor(r.session.harnessId)} onPointerMove={() => i !== active && setActive(i)} onClick={(e) => actionable && pick(r, isModKey(e))}>
        <div className="chat-result-head">
          <HarnessMark harness={r.session.harnessId} size={15} className="chat-result-mark" />
          <ResultTitle result={r} metadata={mode === "metadata"} />
          <span className={`chat-result-state${r.session.asking ? " is-needs" : ""}`}>{r.session.asking ? <IconWarning size={11} /> : null}{stateLabel(r.session)}</span>
          <span className="chat-result-meta">{r.session.updatedAt ? ago(Date.parse(r.session.updatedAt)) : ""}</span>
        </div>
        <div className="chat-result-subline">
          <span className="badge badge-harness">{harnesses.find((h) => h.id === r.session.harnessId)?.displayName ?? r.session.harnessId}</span>
          {r.session.model ? <span className="inline-tag">{r.session.model}</span> : null}
          <span className="project-name">{projects.get(r.session.workspaceId) ?? ""}</span>
          {r.session.liveChatId ? <span className="chat-result-native"><IconCheck size={11} /> Open session</span> : null}
          {r.contentAvailable === false && mode !== "metadata" && r.hits.every((h) => h.kind === "title") ? <span className="chat-result-unavailable">Title only</span> : null}
        </div>
        {mode !== "metadata" ? r.hits.filter((h) => h.kind !== "title").map((h, n) => <Hit key={n} hit={h} />) : null}
        {r.more > 0 ? <div className="chat-hit-more">+{r.more} more in this chat</div> : null}
      </div>)}
    </div>
    <p className="session-browser-note">{mode === "metadata" ? "Titles and projects; no transcript reads. Choose Everything to search inside sessions." : "A missing transcript is not a negative result. Opening a session uses its native harness and never creates a second writer."}</p>
  </Dialog>;
}
