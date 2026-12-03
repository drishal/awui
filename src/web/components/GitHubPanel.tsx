// Push, create, and stack pull requests using the project's own gh authentication.
// No remote URL or credentials are fabricated here. The server identifies the
// actual branch, PR, and stack layers; this panel presents the confirmed outcome
// only, and every write (push, create, merge, archive) is one deliberate action.
// It is a pane beside the chat (App's work slot), not a dialog, and it is drawn in the Git sheet's language: one facts
// card (branch, upstream with Push beside it, remote, the current PR), then a card per part (checks, the watch, the
// stack, the new pull request). A project whose remote is not on GitHub keeps the facts and Push and says so once,
// instead of offering forms gh would refuse. "Write with <agent>" asks the chat's own harness for a title and a
// description (server/pr-writer.ts): the draft only fills the form, where the person reads it before Create.
import { useEffect, useRef, useState } from "react";
import type { ChatSnapshot, PrDraft, PrStack, WorkspaceInfo } from "../../shared/protocol.js";
import { ApiError, api, errorText } from "../api.js";
import { IconBranch, IconChevronRight, IconInfo, IconRefresh, IconSpark, IconStop, IconX, Spinner } from "../icons.js";
import { Collapse } from "./Collapse.js";
import { Dot } from "./Dot.js";
import { PrTour } from "./PrTour.js";

interface Status {
  available: boolean;
  reason?: string;
  branch: string | null;
  upstream: string | null;
  ahead: number;
  remoteUrl: string | null;
}

interface Check {
  name: string;
  state: string;
  link: string | null;
}

/** A remote URL as a person reads it: `gitlab.com:drishal/dotfiles`, not the whole ssh or https spelling. */
function remoteWords(url: string): string {
  return url.replace(/^(?:https?|ssh|git):\/\/(?:[^@/]+@)?/, "").replace(/^[^@/]+@/, "").replace(/\.git$/, "");
}

export function GitHubPanel({ workspace, chat, agentName, onClose, onOpen }: { workspace: WorkspaceInfo; chat: ChatSnapshot; /** The chat's harness as the person knows it, for "Write with …". */ agentName: string; onClose: () => void; onOpen: (chat: ChatSnapshot) => void }) {
  const [watching, setWatching] = useState(false);
  const [status, setStatus] = useState<Status | null>(null);
  const [watchedUrl, setWatchedUrl] = useState<string | null>(null);
  const [repairOpen, setRepairOpen] = useState(false);
  const [checks, setChecks] = useState<Check[]>([]);
  const [error, setError] = useState<string | null>(null);
  // Not a GitHub project (gh's own refusal, server/github.ts): the pull-request parts are left out, not shown as errors.
  const [notGitHub, setNotGitHub] = useState<string | null>(null);
  const [prUrl, setPrUrl] = useState<string | null>(null);
  const [prState, setPrState] = useState<string | null>(null);
  const [title, setTitle] = useState("");
  const [base, setBase] = useState("main");
  const [body, setBody] = useState("");
  const [busy, setBusy] = useState<"load" | "push" | "pr" | "merge" | null>("load");
  const [stack, setStack] = useState<PrStack | null>(null);
  const [stackOpen, setStackOpen] = useState(false);
  const [above, setAbove] = useState("");
  const [stackPush, setStackPush] = useState(false);
  const [tourPr, setTourPr] = useState<number | null>(null);
  const [mergeArchive, setMergeArchive] = useState(false);
  const [drafting, setDrafting] = useState<AbortController | null>(null);
  const [writtenBy, setWrittenBy] = useState<string | null>(null);
  const draftStop = useRef<AbortController | null>(null);
  // A draft still being written when the pane closes is stopped: nobody is left to read it.
  useEffect(() => () => draftStop.current?.abort(), []);

  const refresh = async () => {
    setBusy("load");
    try {
      // Status first: it carries the reason gh cannot be used, which the PR and checks calls would only turn into a bare failure.
      const next = await api<Status>(`/api/workspaces/${workspace.id}/github`);
      setStatus(next);
      setError(null);
      if (!next.available) {
        setChecks([]);
        setPrUrl(null);
        setTourPr(null);
        return;
      }
      const [check, current] = await Promise.allSettled([
        api<{ checks: Check[] }>(`/api/workspaces/${workspace.id}/github/checks`),
        api<{ pr: { url: string; title: string; state: string; isDraft: boolean } | null }>(`/api/workspaces/${workspace.id}/github/pr`),
      ]);
      const foreign = check.status === "rejected" && check.reason instanceof ApiError && check.reason.code === "no_github_remote";
      setNotGitHub(foreign ? errorText(check.reason) : null);
      setChecks(check.status === "fulfilled" ? check.value.checks : []);
      if (current.status === "fulfilled") {
        setPrUrl(current.value.pr?.url ?? null);
        setPrState(current.value.pr ? (current.value.pr.isDraft ? "DRAFT" : current.value.pr.state) : null);
        if (current.value.pr && !title) setTitle(current.value.pr.isDraft ? `${current.value.pr.title} — update` : current.value.pr.title);
      }
      if (foreign) return;
      const mine = await api<{ watches: Array<{ url: string }> }>(`/api/chats/${chat.chatId}/pr-watches`).catch(() => null);
      setWatchedUrl(mine?.watches[0]?.url ?? null);
      const failed = [check, current].find((r) => r.status === "rejected");
      if (failed) setError(errorText(failed.reason));
      // The tour opens only when asked: opening it by itself would hide every other part of the pane behind it.
      if (current.status === "fulfilled" && !current.value.pr) setTourPr(null);
      setStack((await api<{ stacks: PrStack[] }>(`/api/workspaces/${workspace.id}/pr-stack`)).stacks[0] ?? null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  };

  useEffect(() => { void refresh(); }, [workspace.id]);

  const push = async () => {
    setBusy("push"); setError(null);
    try {
      await api(`/api/workspaces/${workspace.id}/github/push`, { method: "POST", body: {} });
      await refresh();
    } catch (e) { setError(errorText(e)); }
    finally { setBusy(null); }
  };
  const create = async () => {
    setBusy("pr"); setError(null);
    try {
      const result = await api<{ url: string; title: string; base: string }>(`/api/workspaces/${workspace.id}/github/pr`, { body: { title, base, body } });
      setPrUrl(result.url);
      await refresh();
    } catch (e) { setError(errorText(e)); }
    finally { setBusy(null); }
  };
  /** Stack above #N when one is named, else start a stack on the target branch. */
  const stackUp = async () => {
    setBusy("pr"); setError(null);
    try {
      const request = above.trim() ? { above: Number(above), title, body, push: stackPush } : { base, title, body, push: stackPush };
      const result = await api<{ stack: PrStack }>(`/api/workspaces/${workspace.id}/pr-stack`, { body: request });
      setStack(result.stack);
      setTitle(""); setBody(""); setAbove(""); setWrittenBy(null);
      await refresh();
    } catch (e) { setError(errorText(e)); }
    finally { setBusy(null); }
  };
  const merge = async () => {
    if (!stack) return;
    setBusy("merge"); setError(null);
    try {
      const result = await api<{ stack: PrStack; refusal: { pr: number; message: string } | null; archiveRefusals: Array<{ pr: number; message: string }> }>(`/api/workspaces/${workspace.id}/pr-stack/${stack.id}/merge`, { method: "POST", body: { archive: mergeArchive } });
      setStack(result.stack);
      const notes: string[] = [];
      if (result.refusal) notes.push(`#${result.refusal.pr} could not be merged: ${result.refusal.message}`);
      for (const refusal of result.archiveRefusals) notes.push(`#${refusal.pr}'s checkout could not be archived: ${refusal.message}`);
      if (notes.length > 0) setError(notes.join(" · "));
    } catch (e) {
      setError(errorText(e));
    } finally { setBusy(null); }
  };
  const draft = async () => {
    const stop = new AbortController();
    draftStop.current = stop;
    setDrafting(stop); setError(null);
    try {
      const result = await api<PrDraft>(`/api/chats/${chat.chatId}/pr-draft`, { body: { base: base.trim() || "main" }, signal: stop.signal });
      setTitle(result.title);
      setBody(result.body);
      setWrittenBy(`${result.writer.harnessName}${result.writer.model ? ` · ${result.writer.model}` : ""}${result.base ? "" : " · no diff: no such target branch"}${result.diffCut ? " · diff cut" : ""}`);
    } catch (e) {
      if (!stop.signal.aborted) setError(errorText(e));
    } finally {
      if (draftStop.current === stop) draftStop.current = null;
      setDrafting(null);
    }
  };

  const canWrite = chat.capabilities.supportsReadOnlyOpen === true;
  const prNumber = /\/pull\/(\d+)$/.exec(prUrl ?? "")?.[1];
  const failing = checks.filter((check) => /fail|error|cancel|timeout/i.test(check.state)).length;
  const passing = checks.filter((check) => check.state === "pass").length;
  const github = status?.available === true && notGitHub === null;

  return <section className="github-pane" aria-label={`GitHub for ${workspace.name}`} onKeyDown={(e) => {
    // Escape inside a field belongs to the field (a draft PR description is not thrown away by a stray key).
    const field = e.target instanceof HTMLElement && e.target.closest("input, textarea, select");
    if (e.key === "Escape" && !field && !e.defaultPrevented) { e.stopPropagation(); onClose(); }
  }}>
    <header className="github-head">
      <div className="git-title">
        <h2><IconBranch size={16} /> GitHub</h2>
        <p className="muted" title={status?.remoteUrl ?? workspace.path}>{workspace.name}{status?.remoteUrl ? <><Dot />{remoteWords(status.remoteUrl)}</> : null}</p>
      </div>
      <div className="git-head-actions">
        <button type="button" className="icon-btn" aria-label="Refresh GitHub status" title="Refresh" disabled={busy !== null} onClick={() => void refresh()}><IconRefresh size={15} /></button>
        <button type="button" className="icon-btn" aria-label="Close GitHub panel" onClick={onClose}><IconX size={16} /></button>
      </div>
    </header>
    <div className="github-body">
      <dl className="git-facts">
        <dt>Branch</dt>
        <dd><code>{status?.branch ?? (status ? "detached HEAD" : "…")}</code></dd>
        <dt>Upstream</dt>
        <dd className="github-upstream">
          {status?.upstream ? <><code>{status.upstream}</code><span className="git-fact-meta">{status.ahead === 0 ? "up to date" : `${status.ahead} to push`}</span></> : <span className="muted">not pushed yet</span>}
          <button className="btn btn-small" disabled={busy !== null || !status?.available || !status.branch} onClick={() => void push()}>{busy === "push" ? "Pushing…" : status?.upstream ? "Push" : "Push and track"}</button>
        </dd>
        {github ? <>
          <dt>Pull request</dt>
          <dd>
            {prUrl ? <>
              <a href={prUrl} target="_blank" rel="noreferrer">#{prNumber ?? "?"}</a>
              {prState ? <span className={`github-chip is-${prState.toLowerCase()}`}>{prState.toLowerCase()}</span> : null}
              <button className="btn btn-small btn-ghost" disabled={busy !== null} onClick={() => prNumber ? setTourPr(Number(prNumber)) : setError("This pull-request URL has no readable PR number")}>Guided PR tour</button>
            </> : <span className="muted">none for this branch</span>}
          </dd>
          {prUrl ? <>
            <dt>Checks</dt>
            <dd>{checks.length === 0 ? <span className="muted">none reported</span> : <span className="git-fact-meta"><span className={failing > 0 ? "github-check is-fail" : "github-check is-pass"}>{failing > 0 ? `${failing} failing` : "all passing"}</span><Dot />{passing}/{checks.length} passed</span>}</dd>
          </> : null}
        </> : null}
      </dl>

      {error ? <p className="git-write-error" role="alert">{error}</p> : null}
      {status && !status.available ? <p className="github-note"><IconInfo size={14} /> <span>{status.reason ?? "GitHub is not available on this machine. Install gh and log in on the server."} awui never reads those credentials.</span></p> : null}
      {notGitHub ? <p className="github-note"><IconInfo size={14} /> <span>Pull requests and checks need a GitHub remote; this project's is {status?.remoteUrl ? remoteWords(status.remoteUrl) : "not set"}. Push still works through git.</span></p> : null}

      {github && tourPr !== null && prUrl ? <PrTour workspaceId={workspace.id} pr={tourPr} onClose={() => setTourPr(null)} /> : github ? <>
        {prUrl && checks.length > 0 ? <section className="github-card" aria-label="Checks">
          <h3 className="git-group-head">Checks <span className="git-group-count">{checks.length}</span></h3>
          <ul className="github-checks">
            {checks.map((check) => <li key={check.name}>
              <span className={`github-dot is-${check.state}`} aria-hidden="true" />
              <span className="github-check-name">{check.name}</span>
              <span className={`github-check is-${check.state}`}>{check.state}</span>
              {check.link ? <a href={check.link} target="_blank" rel="noreferrer">View</a> : null}
            </li>)}
          </ul>
        </section> : null}

        {prUrl ? <section className="github-card" aria-label="Pull request activity">
          <h3 className="git-group-head">Watch this PR</h3>
          <p className="github-card-text">{watchedUrl === prUrl ? "This chat owns the watch. A real check or review change prompts it; repeated polls stay quiet." : "One opt-in watch for this chat. Activity goes to you here, never to another workspace chat."}</p>
          <div className="github-actions">
            {!chat.sessionId ? <p className="muted">Wait for this chat's native session, then register.</p> : watchedUrl !== prUrl ? <button className="btn btn-small" disabled={watching} onClick={() => {
              setWatching(true);
              void api(`/api/chats/${chat.chatId}/pr-watch`, { body: { url: prUrl } }).then(() => setWatchedUrl(prUrl)).catch((e: unknown) => setError(errorText(e))).finally(() => setWatching(false));
            }}>Watch this PR</button> : <button className="btn btn-small btn-ghost" disabled={watching} onClick={() => {
              void api(`/api/chats/${chat.chatId}/pr-watch`, { method: "DELETE", body: { url: prUrl } }).then(() => setWatchedUrl(null)).catch((e: unknown) => setError(errorText(e)));
            }}>Unwatch this PR</button>}
            {failing > 0 && !repairOpen ? <button type="button" className="btn btn-small btn-ghost" disabled={chat.capabilities.readOnlyHarness} onClick={() => setRepairOpen(true)}>Offer CI repair</button> : null}
          </div>
          <Collapse open={failing > 0 && repairOpen}>
            <div className="github-repair">
              <p>Start a new {agentName} chat with the failing checks and their evidence. The agent fixes only those and reports local results; no push happens automatically.</p>
              <div className="github-actions">
                <button type="button" className="btn btn-small" onClick={() => {
                  void api<{ chat: ChatSnapshot }>(`/api/workspaces/${workspace.id}/pr-repair`, { body: { url: prUrl, harnessId: chat.harnessId } }).then((response) => { setRepairOpen(false); onOpen(response.chat); }).catch((e: unknown) => setError(errorText(e)));
                }}>Start repair chat</button>
                <button type="button" className="btn btn-small btn-ghost" onClick={() => setRepairOpen(false)}>Cancel</button>
              </div>
            </div>
          </Collapse>
        </section> : null}

        {stack && stack.layers.length > 0 ? <section className="github-card" aria-label="Stack">
          <h3 className="git-group-head">Stack <span className="git-group-count">{stack.layers.length}</span></h3>
          <p className="github-card-text">Merged bottom-up: each layer goes in after the one below it. Creating a stacked PR does not push or merge anything by itself.</p>
          <ul className="github-stack">
            {stack.layers.map((layer) => <li key={layer.pr} className="github-stack-row">
              <a href={layer.url} target="_blank" rel="noreferrer">#{layer.pr}</a>
              <span className="github-stack-title">{layer.title}</span>
              <span className={`github-chip is-${layer.state.toLowerCase()}`}>{layer.state.toLowerCase()}</span>
              <span className="muted github-stack-base">→ {layer.baseBranch}</span>
              {layer.checks.length > 0 ? <span className="github-stack-checks">{layer.checks.filter((c) => c.state === "pass").length}/{layer.checks.length} checks</span> : null}
            </li>)}
          </ul>
          <div className="github-actions">
            <button className="btn btn-small btn-primary" disabled={busy !== null || !stack.layers.some((l) => l.state === "OPEN" || l.state === "DRAFT")} onClick={() => void merge()}>{busy === "merge" ? "Merging stack…" : "Merge stack bottom-up"}</button>
            <label className="github-check-row"><input type="checkbox" checked={mergeArchive} onChange={(e) => setMergeArchive(e.target.checked)} />Archive checkouts whose PRs merge</label>
          </div>
        </section> : null}

        <section className="github-card github-compose" aria-label="New pull request">
          <div className="github-compose-head">
            <h3 className="git-group-head">New pull request</h3>
            {drafting ? <button type="button" className="btn btn-small btn-ghost github-write" onClick={() => drafting.abort()}><Spinner size={12} /> Writing… <IconStop size={12} /></button>
              : <button type="button" className="btn btn-small btn-ghost github-write" disabled={!canWrite || busy !== null} title={canWrite ? `${agentName} reads this branch's commits and diff, and this chat, in a hidden read-only chat` : `${agentName} cannot be opened read-only, so it cannot write unattended`} onClick={() => void draft()}><IconSpark size={13} /> Write with {agentName}</button>}
          </div>
          <label className="github-field"><span>Title</span><input className="input" value={title} onChange={(e) => setTitle(e.target.value)} maxLength={200} placeholder="What changed, concisely" disabled={drafting !== null} /></label>
          <label className="github-field"><span>Description</span><textarea className="input" rows={8} value={body} onChange={(e) => setBody(e.target.value)} maxLength={20000} placeholder="Why this change matters and how it was verified" disabled={drafting !== null} /></label>
          {writtenBy ? <p className="github-written">Written by {writtenBy}. Read it before you create the pull request.</p> : null}
          <label className="github-field is-inline"><span>Into</span><input className="input" value={base} onChange={(e) => setBase(e.target.value)} maxLength={120} aria-label="Target branch" /></label>
          <button type="button" className="github-fold" aria-expanded={stackOpen} onClick={() => setStackOpen((open) => !open)}>
            <IconChevronRight size={13} className="fold-chevron" /> Stack it on another pull request
          </button>
          <Collapse open={stackOpen} unfurl>
            <div className="github-stack-fields">
              <label className="github-field is-inline"><span>Above #</span><input className="input" value={above} onChange={(e) => setAbove(e.target.value.replace(/\D/g, ""))} maxLength={5} inputMode="numeric" aria-label="Stack above (PR number)" placeholder={`empty: start a stack on ${base || "the target"}`} /></label>
              <label className="github-check-row"><input type="checkbox" checked={stackPush} onChange={(e) => setStackPush(e.target.checked)} />Push the checked-out branch to origin first</label>
            </div>
          </Collapse>
          <div className="github-actions is-end">
            {stackOpen
              ? <button className="btn btn-primary" disabled={busy !== null || drafting !== null || !title.trim() || (!above.trim() && !base.trim())} onClick={() => void stackUp()}>{busy === "pr" ? "Creating pull request…" : above.trim() ? `Stack above #${above}` : `Start a stack on ${base || "the target"}`}</button>
              : <button className="btn btn-primary" disabled={busy !== null || drafting !== null || !title.trim() || !base.trim()} onClick={() => void create()}>{busy === "pr" ? "Creating pull request…" : "Create pull request"}</button>}
          </div>
          <p className="github-card-text">Creating a pull request never pushes or merges; push first so the branch exists on GitHub.</p>
        </section>
      </> : null}
    </div>
  </section>;
}
