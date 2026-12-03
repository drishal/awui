// Browse sessions (Ctrl+Shift+H): every native session, the unified inbox's way to an older one. Two scopes:
// Titles reads only the overview the sidebar already holds (titles, projects, harnesses: instant, no
// transcript read), and Messages is the server's bounded ChatSearcher over readable transcripts. Neither
// starts a harness or keeps a second store, and an unreadable transcript is reported, never shown as a miss.
// Rows are a quiet list in the palette's manner — the harness's logo, the title, project and harness under
// it — so a session reads the same here as in the sidebar.
import { useEffect, useMemo, useRef, useState } from "react";
import type { ChatSearch as SearchResult, ChatSearchHit, ChatSearchResult, HarnessStatus, ProjectSession, SessionsOverview, WorkspaceInfo } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { harnessColor } from "../harness-colors.js";
import { IconSearch, IconTerminal, IconWarning } from "../icons.js";
import { ago } from "../turns.js";
import { Dialog } from "./Dialog.js";
import { HarnessMark } from "./HarnessMark.js";
import { Select } from "./Select.js";
import { Segmented } from "./Segmented.js";
import { isModKey, keyHint } from "../shortcuts.js";
import { browserSessions, matchesBrowserFilters, type BrowserAge, type BrowserStatus, type SessionBrowserFilters } from "../unified-navigation.js";
import { plainTitle } from "../plain-title.js";

const KIND_LABEL: Record<ChatSearchHit["kind"], string> = { title: "Title", prompt: "You", answer: "Reply", tool: "Tool" };
/** Titles mode lists at most this many rows; the filters and the query narrow the rest. */
const BROWSE_CAP = 200;

type Mode = "titles" | "messages";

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

/** Where the query's words sit in a title, for the Titles mode's marks (the server marks Messages' own). */
function titleRanges(title: string, query: string): Array<[number, number]> {
  const lower = title.toLowerCase();
  const out: Array<[number, number]> = [];
  for (const word of query.toLowerCase().split(/\s+/).filter(Boolean)) {
    const at = lower.indexOf(word);
    if (at >= 0) out.push([at, at + word.length]);
  }
  return out.sort((a, b) => a[0] - b[0]);
}

function Hit({ hit }: { hit: ChatSearchHit }) {
  return (
    <div className={`chat-hit chat-hit-${hit.kind}`}>
      <span className="chat-hit-kind">
        {hit.kind === "tool" ? <IconTerminal size={11} /> : null}
        {KIND_LABEL[hit.kind]}
      </span>
      <span className="chat-hit-text">
        <Marked text={hit.snippet} ranges={hit.ranges} />
      </span>
    </div>
  );
}

/** A state worth a word: an ordinary recent session says nothing, so the ones that matter stand out. */
function stateWord(s: ProjectSession, now: number): { text: string; tone: "warn" | "accent" | "muted" } | null {
  if (s.asking) return { text: "Needs you", tone: "warn" };
  if (s.status && s.status !== "idle" && s.status !== "error" && s.status !== "disposed") return { text: "Working", tone: "accent" };
  if (s.archived) return { text: "Archived", tone: "muted" };
  if (s.settled) return { text: "Settled", tone: "muted" };
  if ((s.snoozedUntil ?? 0) > now) return { text: "Snoozed", tone: "muted" };
  return null;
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
  /** The sidebar's overview: Titles reads it as it is, so browsing never rescans anything. */
  overview?: SessionsOverview;
  onOpen: (result: ChatSearchResult, word: string, workspace: WorkspaceInfo | undefined, newTab?: boolean) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState(initialQuery);
  const [mode, setMode] = useState<Mode>("titles");
  const [filters, setFilters] = useState<SessionBrowserFilters>({ harnessId: null, workspaceId: null, status: "all", age: "all" });
  const [found, setFound] = useState<{ key: string; data: SearchResult } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [active, setActive] = useState(0);
  const [fetched, setFetched] = useState<SessionsOverview | null>(null);
  const overview = supplied ?? fetched ?? { workspaces: [], sessions: [], errors: [] };
  const list = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const seq = useRef(0);
  const q = query.trim();
  const now = Date.now();
  const names = useMemo(() => new Map(harnesses.map((h) => [h.id as string, h.displayName])), [harnesses]);
  const key = `${filters.harnessId ?? ""}\0${q}`;

  useEffect(() => {
    if (supplied) return;
    void api<SessionsOverview>("/api/sessions").then(setFetched).catch(() => undefined);
  }, [supplied]);

  // Messages: the server's bounded read, debounced; a reply for an older query is dropped, never shown.
  useEffect(() => {
    setActive(0);
    const mine = ++seq.current;
    if (mode !== "messages" || q.length < 2) {
      setBusy(false);
      setError(null);
      return;
    }
    setBusy(true);
    const timer = window.setTimeout(() => {
      const params = new URLSearchParams({ q, ...(filters.harnessId ? { harnessId: filters.harnessId } : {}) });
      api<SearchResult>(`/api/sessions/search?${params}`)
        .then((data) => {
          if (mine !== seq.current) return;
          setFound({ key, data });
          setError(null);
          setBusy(false);
        })
        .catch((e: unknown) => {
          if (mine !== seq.current) return;
          setError(errorText(e));
          setBusy(false);
        });
    }, 220);
    return () => window.clearTimeout(timer);
  }, [key, mode]);
  useEffect(() => setActive(0), [filters, mode]);

  const stale = mode === "messages" && found !== null && found.key !== key;
  const titles = useMemo(
    () => (mode === "titles" ? browserSessions(overview, filters, q, names, now).slice(0, BROWSE_CAP).map((session): ChatSearchResult => ({ session, hits: [], more: 0 })) : []),
    [mode, overview, filters, q, names],
  );
  // The search route filters by harness only: project, state and age narrow its answer here, by the same rules.
  const messages = mode === "messages" && !stale && q.length >= 2 ? (found?.data.results ?? []).filter((r) => matchesBrowserFilters(r.session, filters, now)) : [];
  const results = mode === "titles" ? titles : messages;
  const actionable = mode === "titles" || (!busy && !stale && found !== null);
  const workspaces = mode === "messages" && found ? found.data.workspaces : overview.workspaces;
  const projects = useMemo(() => new Map([...overview.workspaces, ...workspaces].map((w) => [w.id, w.name])), [overview.workspaces, workspaces]);
  const word = useMemo(() => [...q.split(/\s+/)].sort((a, b) => b.length - a.length)[0] ?? q, [q]);
  const pick = (r: ChatSearchResult, newTab = false) => {
    onOpen(r, mode === "titles" ? "" : word, workspaces.find((w) => w.id === r.session.workspaceId) ?? overview.workspaces.find((w) => w.id === r.session.workspaceId), newTab);
    onClose();
  };
  const data = mode === "messages" && !stale ? found?.data : undefined;
  const unavailable = (data?.titularOnly ?? 0) + (data?.failed ?? 0);
  const status = error ?? (() => {
    if (mode === "titles") {
      if (results.length === 0) return q ? "No session title, project, or harness matches" : "No sessions match these filters";
      const capped = results.length >= BROWSE_CAP ? `First ${BROWSE_CAP}` : `${results.length}`;
      return q ? `${capped} ${results.length === 1 ? "session matches" : "sessions match"}` : `${capped} ${results.length === 1 ? "session" : "sessions"}, newest first`;
    }
    if (q.length < 2) return "Type two characters or more to search what was said in every session.";
    if (busy || stale) return "Searching…";
    const gaps = unavailable > 0 ? ` · ${unavailable} ${unavailable === 1 ? "transcript" : "transcripts"} could not be read` : "";
    if (results.length > 0) return `${results.length}${data?.truncated ? "+" : ""} ${results.length === 1 ? "session" : "sessions"}${gaps}`;
    return `No matches in readable messages${gaps}`;
  })();

  useEffect(() => {
    list.current?.querySelector<HTMLElement>(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);
  const set = <K extends keyof SessionBrowserFilters>(part: K, value: SessionBrowserFilters[K]) => setFilters((f) => ({ ...f, [part]: value }));
  const newTabHint = keyHint("Mod+Enter");

  return (
    <Dialog title="Browse sessions" onClose={onClose} className="chat-search-dialog">
      <label className="model-search chat-search-box">
        <IconSearch size={15} />
        <input
          ref={input}
          className="chat-search-input"
          type="search"
          autoFocus
          aria-label="Search sessions"
          placeholder={mode === "titles" ? "Find a session by title, project, or harness" : "Search what was said in every session"}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.preventDefault();
              onClose();
            } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
              e.preventDefault();
              setActive((i) => Math.max(0, Math.min(results.length - 1, i + (e.key === "ArrowDown" ? 1 : -1))));
            } else if (e.key === "Enter" && actionable) {
              const r = results[active];
              if (r) {
                e.preventDefault();
                pick(r, isModKey(e));
              }
            }
          }}
        />
      </label>
      <div className="session-browser-bar">
        <Segmented
          label="Search in"
          value={mode}
          options={[
            { value: "titles", label: "Titles", title: "Titles, projects, and harnesses: nothing is read from a transcript" },
            { value: "messages", label: "Messages", title: "What was said: prompts, replies, and tool targets, in every readable transcript" },
          ]}
          onChange={(next) => {
            setMode(next);
            // The scope is a refinement of what is being typed: the words keep the focus.
            input.current?.focus();
          }}
        />
        <div className="session-browser-filters">
          <Select label="Filter by harness" value={filters.harnessId ?? ""} onChange={(v) => set("harnessId", v || null)} options={[{ value: "", label: "Any harness" }, ...harnesses.map((h) => ({ value: h.id, label: h.displayName }))]} />
          <Select label="Filter by project" value={filters.workspaceId ?? ""} onChange={(v) => set("workspaceId", v || null)} options={[{ value: "", label: "Any project" }, ...overview.workspaces.map((w) => ({ value: w.id, label: w.name }))]} />
          <Select
            label="Filter by state"
            value={filters.status}
            onChange={(v) => set("status", v as BrowserStatus)}
            options={(
              [
                ["all", "Any state"],
                ["needs", "Needs you"],
                ["working", "Working"],
                ["settled", "Settled"],
                ["snoozed", "Snoozed"],
                ["archived", "Archived"],
              ] as const
            ).map(([value, label]) => ({ value, label }))}
          />
          <Select
            label="Filter by age"
            value={filters.age}
            onChange={(v) => set("age", v as BrowserAge)}
            options={(
              [
                ["all", "Any time"],
                ["today", "Today"],
                ["week", "Past 7 days"],
                ["month", "Past 30 days"],
                ["older", "Before today"],
              ] as const
            ).map(([value, label]) => ({ value, label }))}
          />
        </div>
      </div>
      <p className={`search-status${unavailable > 0 ? " has-unavailable" : ""}`} role="status">
        {status}
      </p>
      <div className={`chat-search-results${stale || busy ? " is-stale" : ""}`} ref={list} role="listbox" aria-label="Sessions found">
        {results.map((r, i) => {
          const s = r.session;
          const harness = names.get(s.harnessId) ?? s.harnessId;
          const project = projects.get(s.workspaceId) ?? "";
          const title = plainTitle(s.title) || "New chat";
          const named = r.hits.find((h) => h.kind === "title");
          const word = stateWord(s, now);
          return (
            <div
              key={s.id}
              role="option"
              aria-selected={i === active}
              aria-label={`${title}, ${project ? `${project}, ` : ""}${harness}${word ? `, ${word.text}` : ""}`}
              data-index={i}
              className={`chat-result${i === active ? " is-active" : ""}`}
              style={harnessColor(s.harnessId)}
              onPointerMove={() => i !== active && setActive(i)}
              onClick={(e) => actionable && pick(r, isModKey(e))}
              onAuxClick={(e) => {
                if (e.button !== 1 || !actionable) return;
                e.preventDefault();
                pick(r, true);
              }}
            >
              <span className="chat-result-mark" aria-hidden="true">
                <HarnessMark harness={harnesses.find((h) => h.id === s.harnessId) ?? s.harnessId} size={15} />
              </span>
              <div className="chat-result-body">
                <div className="chat-result-head">
                  <span className="chat-result-title">{named ? <Marked text={named.snippet} ranges={named.ranges} /> : <Marked text={title} ranges={mode === "titles" && q ? titleRanges(title, q) : []} />}</span>
                  {word ? (
                    <span className={`chat-result-state is-${word.tone}`}>
                      {word.tone === "warn" ? <IconWarning size={11} /> : null}
                      {word.text}
                    </span>
                  ) : null}
                  <span className="chat-result-meta">{s.updatedAt ? ago(Date.parse(s.updatedAt)) : ""}</span>
                </div>
                <div className="chat-result-subline">
                  {project ? <span className="chat-result-project">{project}</span> : null}
                  <span className="chat-result-harness">{harness}</span>
                  {s.model ? <span className="chat-result-model">{s.model}</span> : null}
                  {s.liveChatId ? <span className="chat-result-live">Open</span> : null}
                  {mode === "messages" && r.contentAvailable === false && r.hits.every((h) => h.kind === "title") ? <span className="chat-result-unavailable">Title only</span> : null}
                </div>
                {mode === "messages" ? r.hits.filter((h) => h.kind !== "title").map((h, n) => <Hit key={n} hit={h} />) : null}
                {r.more > 0 ? <div className="chat-hit-more">+{r.more} more in this session</div> : null}
              </div>
            </div>
          );
        })}
      </div>
      <p className="session-browser-note">
        <span>
          <kbd>↑</kbd>
          <kbd>↓</kbd> move
        </span>
        <span>
          <kbd>Enter</kbd> open
        </span>
        <span>
          <kbd>{newTabHint}</kbd> new tab
        </span>
        {mode === "messages" ? <span className="session-browser-honest">Hermes sessions without a live chat have no transcript to read: only their titles match.</span> : null}
      </p>
    </Dialog>
  );
}
