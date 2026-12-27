// The Settings dialog's Computers section (the linked-computers plan's owner
// surfaces): this computer's own card, then one row per linked computer with
// its state line, level editor, folder grant and pause/resume/unlink, the
// pairing code this computer mints, a code from the other computer pasted
// back, nearby computers found on the network, and the nearby requests and
// ask-first approvals waiting on an answer here. One panel, always mounted
// like every section (so the settings search can read its rows), polling
// GET /api/computers every 3 s while it is the section on screen. Everything
// mutating goes through /api/computers — the owner's own routes, behind the
// same sign-in as the rest of Settings — and every server refusal surfaces
// in the panel's error line, never swallowed. The state words and the level
// words are the same ones the Rune client's computers_ui draws, so both
// surfaces read alike.
import { useEffect, useState } from "react";
import type { Computer, ComputerLevel, ComputersResponse, NearbyComputer, PairingResponse } from "../api.js";
import { ApiError, api, errorText } from "../api.js";
import { startAlignedTimer } from "../aligned-clock.js";
import { Collapse } from "./Collapse.js";
import { ConfirmButton } from "./ConfirmButton.js";
import { FormRow } from "./FormRow.js";
import { IconChevronDown, IconPlus, IconX } from "../icons.js";
import { Select } from "./Select.js";

/** The dialog's section ids (SettingsDialog's own list); this panel is one of them. */
export type SectionIdOf = string;

const POLL_MS = 3_000;

/** The grant levels, as the row's chip and the level menu say them. */
const LEVELS: ReadonlyArray<{ value: ComputerLevel; pill: string; hint: string }> = [
  { value: "not_allowed", pill: "Not allowed", hint: "Linked, but sees nothing here" },
  { value: "see_sessions", pill: "See sessions", hint: "Reads the session list and transcripts" },
  { value: "run_agents", pill: "Run agents", hint: "Opens chats and delegated agents" },
  { value: "full_control", pill: "Full control", hint: "Also edits files and opens terminals" },
];

/** The most this computer may do on a linked one: everything that one allows, or less. Nothing at all is a pause.
 *  The words are awui-view's (computers.rs, LIMITS), so the native client's control reads the same. */
const LIMITS: ReadonlyArray<{ value: ComputerLevel | ""; pill: string; hint: string }> = [
  { value: "", pill: "Everything", hint: "All that computer allows" },
  { value: "run_agents", pill: "Run agents", hint: "Opens chats and delegated agents" },
  { value: "see_sessions", pill: "See sessions", hint: "Reads the session list and transcripts" },
];

/** Under that control: what the other computer allows, and that only it can allow more. */
const limitHint = (computer: Computer): string => {
  const name = computer.nickname?.trim() || computer.name;
  return computer.outboundOffer
    ? `${name} allows: ${chipLabel(computer.outboundOffer)}. Choose less to hold this computer's chats and agents back; only ${name} can allow more.`
    : `${name} has not said what it allows yet.`;
};

const chipLabel = (level: ComputerLevel): string => LEVELS.find((l) => l.value === level)?.pill ?? level;
function seenAgo(seenS: number, now: number): string {
  const secs = Math.max(0, now / 1000 - seenS);
  const min = Math.round(secs / 60);
  if (min < 1) return "just now";
  if (min < 60) return `${min} min ago`;
  const h = Math.round(min / 60);
  if (h < 48) return `${h} h ago`;
  return `${Math.round(h / 24)} days ago`;
}

/** How the computer is reached, from its addresses: a Tailscale address (100.64.0.0/10) says
 *  "Tailscale", any other "This network", none nothing. */
function routeWord(addresses: string[] | undefined): string | null {
  const first = addresses?.[0];
  if (!first) return null;
  // "100.101.2.3:4790", "[fd7a::1]:4790" or a bare address: only the IPv4 host part decides Tailscale.
  const host = (first.includes(":") ? first.slice(0, first.lastIndexOf(":")) : first).replace(/^\[|\]$/g, "");
  const octets = host.split(".").map((o) => Number.parseInt(o, 10));
  const tailscale = octets.length === 4 && octets.every((n) => Number.isInteger(n)) && octets[0] === 100 && octets[1]! >= 64 && octets[1]! < 128;
  const v6 = host.toLowerCase().startsWith("fd7a:115c:a1e0");
  return tailscale || v6 ? "Tailscale" : "This network";
}

/** The row's second line: "Online · Tailscale", "Offline · last seen 3 h ago", "Paused", or the identity warning. */
function stateLine(computer: Computer, now: number): string {
  if (computer.state === "identity_changed") return "Identity changed: this is not the computer you linked. Unlink it, then link again.";
  const parts: string[] = [];
  if (computer.paused || computer.state === "paused") parts.push("Paused");
  else if (computer.state === "online") {
    parts.push("Online");
    const route = routeWord(computer.addresses);
    if (route) parts.push(route);
  } else {
    parts.push("Offline");
    parts.push(computer.lastSeen !== null && computer.lastSeen !== undefined ? `last seen ${seenAgo(computer.lastSeen, now)}` : "not seen yet");
  }
  return parts.join(" · ");
}

/** The fingerprint as hex in groups of four, for the identity line. */
function groupedHex(hex: string): string {
  return (hex.match(/.{1,4}/g) ?? []).join(" ");
}

/** "Expires in 9:42", counting down to "This code has expired". */
function expiryWords(expiresAtMs: number, now: number): string {
  const left = Math.floor((expiresAtMs - now) / 1000);
  if (left <= 0) return "This code has expired";
  if (left >= 3600) return `Expires in ${Math.floor(left / 3600)}:${String(Math.floor((left % 3600) / 60)).padStart(2, "0")}:${String(left % 60).padStart(2, "0")}`;
  return `Expires in ${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`;
}

/** An approval's or request's remaining time, in the largest whole unit that is not zero. */
function timeLeft(expiresAt: number | null | undefined, now: number): string {
  if (expiresAt === null || expiresAt === undefined) return "";
  const ms = expiresAt - now;
  if (ms <= 0) return "expired";
  const minutes = Math.floor(ms / 60_000);
  return minutes >= 1 ? `${minutes}m left` : `${Math.max(1, Math.floor(ms / 1000))}s left`;
}

/** Why a pasted code cannot be sent yet, before asking the server; null when it looks like a code. */
function codeIssue(text: string): string | null {
  const code = text.trim();
  if (!code) return "Paste the code from the other computer";
  if (!code.startsWith("awui-link:")) return "That is not an awui linking code: it starts with awui-link:";
  return null;
}

/** A link refusal in the panel's words, from the server's error code; the server's message otherwise. */
function linkRefusal(code: string, message: string): string {
  switch (code) {
    case "code_expired": return "This code has expired: make a new one on the other computer.";
    case "link_refused": return "The other computer refused this code, or it was already used: make a new one.";
    case "invalid_code": return "This code is not complete: copy all of it again.";
    case "identity_changed": return "The other computer answered with a different identity than the code names. Do not link it.";
    case "already_linked": return message;
    case "link_offline": return "Linking is off on this computer: enable it in config.yml first.";
    case "computer_offline":
    case "link_call_timeout": return "Can't reach the other computer at any address it gave: is Tailscale on?";
    default: return message;
  }
}

/** The patch that adds a folder, or null when it is already granted or blank. */
function withFolder(folders: string[], folder: string): string[] | null {
  const clean = folder.trim();
  if (!clean || folders.includes(clean)) return null;
  return [...folders, clean];
}

/** The patch that removes one folder from the grant. */
function withoutFolder(folders: string[], folder: string): string[] {
  return folders.filter((f) => f !== folder);
}

export function ComputersPanel({ current }: { current: SectionIdOf }) {
  const [view, setView] = useState<ComputersResponse | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState(() => Date.now());
  /** Which computer's advanced fold is open. */
  const [advanced, setAdvanced] = useState<Set<string>>(new Set());
  const [folderText, setFolderText] = useState("");
  const [selfName, setSelfName] = useState("");
  const [pairLevel, setPairLevel] = useState<ComputerLevel>("see_sessions");
  /** The code this computer minted: shown once, because its secret is never readable again. */
  const [pairing, setPairing] = useState<PairingResponse | null>(null);
  const [joinCode, setJoinCode] = useState("");
  const [nearby, setNearby] = useState<NearbyComputer[] | null>(null);
  const [nearbyBusy, setNearbyBusy] = useState(false);
  /** The comparison words a nearby computer returned when asked to link. */
  const [words, setWords] = useState<{ name: string; words: string[] } | null>(null);

  const refresh = () => {
    void api<ComputersResponse>("/api/computers")
      .then((v) => {
        setView(v);
        setError(null);
      })
      .catch((e: unknown) => setError(errorText(e)));
  };

  useEffect(() => {
    void refresh();
    // Only the open section keeps polling: the list is one small GET, and the
    // clock also drives the "last seen" and expiry words while it is on screen.
    if (current !== "computers") return;
    return startAlignedTimer(() => {
      setNow(Date.now());
      void refresh();
    }, POLL_MS);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [current === "computers"]);

  const run = async (action: () => Promise<void>): Promise<void> => {
    setError(null);
    try {
      await action();
    } catch (e: unknown) {
      setError(errorText(e));
    }
  };

  const enabled = view !== null;
  const off = view === null;
  const patch = async (id: string, body: Record<string, unknown>): Promise<void> => {
    await api(`/api/computers/${encodeURIComponent(id)}`, { method: "PATCH", body });
    refresh();
  };
  const toggleAdvanced = (id: string) =>
    setAdvanced((state) => {
      const next = new Set(state);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const togglePause = (computer: Computer) => void run(() => patch(computer.id, { paused: !computer.paused }));
  const unlink = (computer: Computer) =>
    void run(async () => {
      await api(`/api/computers/${encodeURIComponent(computer.id)}`, { method: "DELETE", body: {} });
      setAdvanced((state) => {
        const next = new Set(state);
        next.delete(computer.id);
        return next;
      });
      refresh();
    });
  const setLevel = (computer: Computer, level: ComputerLevel) => void run(() => patch(computer.id, { grant: { level } }));
  const addFolder = (computer: Computer) =>
    void run(async () => {
      const folders = withFolder(computer.grant.folders, folderText);
      if (!folders) return;
      await patch(computer.id, { grant: { folders } });
      setFolderText("");
    });
  const removeFolder = (computer: Computer, folder: string) => void run(() => patch(computer.id, { grant: { folders: withoutFolder(computer.grant.folders, folder) } }));
  const setLimit = (computer: Computer, limit: ComputerLevel | null) => void run(() => patch(computer.id, { outboundLimit: limit }));
  const setAskFirst = (computer: Computer, askFirst: boolean) => void run(() => patch(computer.id, { grant: { askFirst } }));

  const saveSelf = () =>
    void run(async () => {
      const name = selfName.trim();
      if (!name) return;
      await api("/api/computers/self", { method: "PATCH", body: { name } });
      setSelfName("");
      refresh();
    });

  const mintCode = () =>
    void run(async () => {
      const made = await api<PairingResponse>("/api/computers/pairing", { method: "POST", body: { level: pairLevel, folders: [] } });
      setPairing(made);
      refresh();
    });
  const closeCode = () =>
    void run(async () => {
      await api("/api/computers/pairing", { method: "DELETE", body: {} });
      setPairing(null);
      refresh();
    });

  const redeem = () =>
    void run(async () => {
      const code = joinCode.trim();
      if (!code || codeIssue(code)) return;
      try {
        await api("/api/computers/link", { method: "POST", body: { code } });
        setJoinCode("");
        setWords(null);
        refresh();
      } catch (e: unknown) {
        if (e instanceof ApiError) setError(linkRefusal(e.code, e.message));
        else setError(errorText(e));
      }
    });

  const lookNearby = () =>
    void run(async () => {
      setNearbyBusy(true);
      try {
        setNearby(await api<NearbyComputer[]>("/api/computers/nearby"));
      } finally {
        setNearbyBusy(false);
      }
    });
  const linkNearby = (row: NearbyComputer) =>
    void run(async () => {
      const said = await api<{ words: string[] }>(`/api/computers/nearby/${encodeURIComponent(row.fingerprint)}/link`, { method: "POST", body: {} });
      setWords({ name: row.name, words: said.words });
    });

  const decide = (id: string | number, approve: boolean) =>
    void run(async () => {
      await api(`/api/computers/requests/${encodeURIComponent(String(id))}/${approve ? "approve" : "decline"}`, { method: "POST", body: {} });
      refresh();
    });

  const code = pairing?.code ?? "";
  const expiresAt = view?.pairing?.expiresAt ?? pairing?.expiresAt ?? 0;

  return (
    <section className="form-section" id="settings-panel-computers" role="tabpanel" aria-labelledby="settings-computers" hidden={current !== "computers"}>
      <h3 id="settings-computers">Computers</h3>
      <p className="form-note">
        {view === null
          ? "Linked computers are another machine's awui joined to this one over its own link listener, so its sessions show here and its agents run on it."
          : off
            ? "Linked computers are off: set link.enabled true in config.yml to link another computer."
            : "Linked computers read this awui as their grant allows. A computer's own level decides what it may do here."}
      </p>
      <div className="form-card">
        <FormRow row="self" label="This computer" desc={view === null ? "…" : `${view.self.name} · port ${view.self.port}${view.self.address ? ` · reachable at ${view.self.address}` : " · listener off"}`}>
          <div className="computers-add">
            <input className="input" aria-label="This computer's name" placeholder={view?.self.name ?? ""} value={selfName} onChange={(e) => setSelfName(e.target.value)} />
            <button type="button" className="btn btn-small" disabled={!enabled || !selfName.trim()} onClick={() => void saveSelf()}>
              Rename
            </button>
          </div>
        </FormRow>
        <FormRow row="fingerprint" label="Identity" desc="This computer's key, so the other side can compare it byte for byte.">
          <code className="computers-hex">{view ? groupedHex(view.self.fingerprint) : ""}</code>
        </FormRow>
      </div>
      <div className="form-card">
        <FormRow row="computers" label="Linked computers" desc="Pause holds a computer's writes and reads here without unlinking it; Resume undoes that. Unlink forgets the pin and the grant." stack>
          {view && view.computers.length > 0 ? (
            <div className="computers-rows">
              {view.computers.map((computer) => {
                // The status dot and the word behind it (the title): a pause wins over the link state, a changed
                // identity wins over everything. The state line says the same fact in words, so the dot is never
                // the only sign.
                const dot = computer.state === "identity_changed"
                  ? { className: "computers-dot is-danger", word: "Identity changed" }
                  : computer.paused || computer.state === "paused"
                    ? { className: "computers-dot is-paused", word: "Paused" }
                    : computer.state === "online"
                      ? { className: "computers-dot is-on", word: "Online" }
                      : { className: "computers-dot", word: "Offline" };
                return (
                <div className="computers-row" key={computer.id}>
                  <span className={dot.className} title={dot.word} />
                  <span className="computers-name">{computer.nickname?.trim() || computer.name}</span>
                  <span className="computers-state">{stateLine(computer, now)}</span>
                  <span className="computers-level">{chipLabel(computer.grant.level)}</span>
                  <Select
                    label={`Level for ${computer.name}`}
                    value={computer.grant.level}
                    options={LEVELS.map((l) => ({ value: l.value, label: l.pill, hint: l.hint }))}
                    disabled={!enabled}
                    onChange={(level) => void setLevel(computer, level as ComputerLevel)}
                  />
                  <button type="button" className="btn btn-small" aria-label={`Pause ${computer.name}`} disabled={!enabled} onClick={() => togglePause(computer)}>
                    {computer.paused ? "Resume" : "Pause"}
                  </button>
                  <ConfirmButton label={`Unlink ${computer.name}`} confirmLabel="Unlink?" className="btn btn-small" iconOnly danger disabled={!enabled} onConfirm={() => unlink(computer)}>
                    Unlink
                  </ConfirmButton>
                  <button type="button" className="btn btn-small btn-ghost" aria-expanded={advanced.has(computer.id)} aria-controls={`computers-advanced-${computer.id}`} onClick={() => toggleAdvanced(computer.id)}>
                    Advanced
                    <IconChevronDown className="fold-chevron" size={13} />
                  </button>
                  <Collapse open={advanced.has(computer.id)} unfurl>
                    <div className="computers-advanced" id={`computers-advanced-${computer.id}`}>
                      <p className="form-desc">
                        {computer.grant.level === "not_allowed"
                          ? `${computer.name} stays linked but cannot see or run anything here.`
                          : computer.grant.level === "see_sessions"
                            ? `${computer.name} can read the sessions here, in:`
                            : computer.grant.level === "run_agents"
                              ? `${computer.name} can open chats and delegated agents here, and read files, in:`
                              : `${computer.name} can run agents, edit files and open terminals here, in:`}
                      </p>
                      {computer.grant.folders.length > 0 ? (
                        <div className="computers-folders">
                          {computer.grant.folders.map((folder) => (
                            <span className="computers-folder" key={folder}>
                              <span className="computers-folder-path">{folder}</span>
                              <button type="button" className="computers-folder-remove" aria-label={`Remove folder ${folder} from ${computer.name}`} disabled={!enabled} onClick={() => removeFolder(computer, folder)}>
                                <IconX size={11} />
                              </button>
                            </span>
                          ))}
                        </div>
                      ) : (
                        <p className="form-empty">{computer.grant.level === "not_allowed" ? "Nothing: this level has no folders." : "No folders: add one to let it in."}</p>
                      )}
                      <div className="computers-add">
                        <input className="input" aria-label={`Folder path to grant ${computer.name}`} placeholder="/path/inside/a/workspace/root" value={folderText} onChange={(e) => setFolderText(e.target.value)} />
                        <button type="button" className="btn btn-small" disabled={!enabled || !folderText.trim()} onClick={() => void addFolder(computer)}>
                          <IconPlus size={13} /> Add folder
                        </button>
                      </div>
                      {computer.grant.level === "full_control" ? (
                        <label className="form-row is-toggle">
                          <span className="form-row-text">
                            <span className="form-label">Ask me first</span>
                            <span className="form-desc">Before {computer.name} edits files or opens a terminal here.</span>
                          </span>
                          <span className="form-control">
                            <input type="checkbox" role="switch" className="switch" checked={computer.grant.askFirst} disabled={!enabled} onChange={(e) => setAskFirst(computer, e.target.checked)} />
                          </span>
                        </label>
                      ) : null}
                      <FormRow label="Most this computer may do there" desc={limitHint(computer)}>
                        <Select
                          label={`Most this computer may do on ${computer.name}`}
                          value={computer.outboundLimit ?? ""}
                          options={LIMITS.map((l) => ({ value: l.value, label: l.pill, hint: l.hint }))}
                          disabled={!enabled}
                          onChange={(limit) => void setLimit(computer, (limit || null) as ComputerLevel | null)}
                        />
                      </FormRow>
                    </div>
                  </Collapse>
                </div>
                );
              })}
            </div>
          ) : (
            <p className="form-empty">{enabled ? "No computers linked yet: mint a code below, or paste one from the other computer." : "None."}</p>
          )}
        </FormRow>
      </div>
      <div className="form-card">
        <FormRow row="pairing" label="Linking code" desc="One single-use code the other computer pastes to link to this one. Its level decides what it may do here." stack>
          <div className="computers-add">
            <Select label="Code level" value={pairLevel} options={LEVELS.map((l) => ({ value: l.value, label: l.pill, hint: l.hint }))} disabled={!enabled} onChange={(v) => setPairLevel(v as ComputerLevel)} />
            <button type="button" className="btn btn-small btn-primary" disabled={!enabled} onClick={() => void mintCode()}>
              <IconPlus size={13} /> Create code
            </button>
          </div>
          {pairing ? (
            <div className="computers-pairing" role="status">
              <div className="dialog-actions">
                <input className="input" readOnly aria-label="Linking code" value={code} onFocus={(e) => e.currentTarget.select()} />
                <button type="button" className="btn btn-small" onClick={() => void navigator.clipboard?.writeText(code)}>
                  Copy code
                </button>
                <button type="button" className="btn btn-small btn-ghost" disabled={!enabled} onClick={() => void closeCode()}>
                  Close code
                </button>
              </div>
              <p className="form-desc">
                {expiryWords(expiresAt, now)} · Level {chipLabel(pairLevel).toLowerCase()} · single use: redeeming it spends the code.
              </p>
            </div>
          ) : null}
        </FormRow>
        <FormRow row="join" label="Paste a code" desc="Paste the code the other computer made. This computer becomes linked once the redemption is accepted there." stack>
          <div className="computers-add">
            <input className="input" aria-label="Linking code from the other computer" placeholder="awui-link:1:…" value={joinCode} onChange={(e) => setJoinCode(e.target.value)} />
            <button type="button" className="btn btn-small btn-primary" disabled={!enabled || !joinCode.trim() || Boolean(codeIssue(joinCode))} onClick={() => void redeem()}>
              Link
            </button>
          </div>
        </FormRow>
      </div>
      <div className="form-card">
        <FormRow row="nearby" label="Nearby computers" desc="Computers on this network or tailnet running awui with linking on. Looking asks each one for its name, nothing more." stack>
          <div className="computers-add">
            <button type="button" className="btn btn-small" disabled={!enabled || nearbyBusy} onClick={() => void lookNearby()}>
              {nearbyBusy ? "Looking…" : "Look for computers"}
            </button>
          </div>
          {nearby !== null && nearby.length > 0 ? (
            <div className="computers-rows">
              {nearby.map((row) => (
                <div className="computers-row" key={row.fingerprint}>
                  <span className="computers-dot is-on" title="Nearby" />
                  <span className="computers-name">{row.name}</span>
                  <span className="computers-state">{row.address}</span>
                  <button type="button" className="btn btn-small" aria-label={`Link ${row.name}`} disabled={nearbyBusy} onClick={() => void linkNearby(row)}>
                    Link
                  </button>
                </div>
              ))}
            </div>
          ) : nearby !== null ? (
            <p className="form-empty">No other computer answered.</p>
          ) : null}
          {words ? (
            <p className="computers-words" role="status">
              Check that {words.name} shows the same words, then approve there: {words.words.join(" · ")}
            </p>
          ) : null}
        </FormRow>
        <FormRow row="requests" label="Waiting for an Accept" desc="Computers that asked to link here over the network. Compare the words with their screen before accepting." stack>
          {view && view.pending.length > 0 ? (
            <div className="computers-rows">
              {view.pending.map((request) => (
                <div className="computers-row" key={request.id}>
                  <span className="computers-name">
                    {request.name}
                    <span className="computers-hex">{request.fingerprint.slice(0, 8)}</span>
                  </span>
                  <span className="computers-state">
                    {request.words ? request.words.join(" · ") : "no words shown"} · {timeLeft(request.expiresAt, now)}
                  </span>
                  <button type="button" className="btn btn-small btn-primary" aria-label={`Accept ${request.name}`} disabled={!enabled} onClick={() => void decide(request.id, true)}>
                    Accept
                  </button>
                  <button type="button" className="btn btn-small btn-ghost" aria-label={`Decline ${request.name}`} disabled={!enabled} onClick={() => void decide(request.id, false)}>
                    Decline
                  </button>
                </div>
              ))}
            </div>
          ) : (
            <p className="form-empty">No one is waiting to be linked.</p>
          )}
        </FormRow>
        <FormRow row="approvals" label="Ask-first approvals" desc="A linked computer's requests that this computer's grant set to ask: approve or deny. Unanswered requests expire." stack>
          {view && view.approvals.length > 0 ? (
            <div className="computers-rows">
              {view.approvals.map((approval) => (
                <div className="computers-row" key={approval.id}>
                  <span className="computers-state">
                    {approval.computer ?? "A linked computer"}: {approval.summary ?? approval.capability ?? approval.method} · {timeLeft(approval.expiresAt, now)}
                  </span>
                  <button type="button" className="btn btn-small btn-primary" aria-label={`Approve ${approval.summary ?? approval.id}`} disabled={!enabled} onClick={() => void decide(approval.id, true)}>
                    Approve
                  </button>
                  <button type="button" className="btn btn-small btn-ghost" aria-label={`Deny ${approval.summary ?? approval.id}`} disabled={!enabled} onClick={() => void decide(approval.id, false)}>
                    Deny
                  </button>
                </div>
              ))}
            </div>
          ) : (
            <p className="form-empty">Nothing is asking.</p>
          )}
        </FormRow>
      </div>
      {error ? (
        <p className="notice notice-error" role="alert">
          {error}
        </p>
      ) : null}
    </section>
  );
}
