// One immutable version of a pinned page, framed by the existing opaque-origin
// primitive. A guest only gets version navigation. Team additionally has owner
// actions: unpin, one-time share URL creation, link revoke.
import { useState } from "react";
import type { PinnedPageView } from "../../shared/protocol.js";
import { documentUrl, pageAction } from "../page-actions.js";
import { htmlRenderFrameHeight, htmlRenderThemeFragment } from "../../shared/html-render.js";
import { HtmlRenderDocument, readTheme } from "./HtmlRenderFrame.js";
import { Dialog } from "./Dialog.js";

export function PageVersionFrame({ page, version, onVersion, guest = false }: {
  page: PinnedPageView;
  version: number;
  onVersion: (version: number) => void;
  guest?: boolean;
}) {
  const [width, setWidth] = useState(900);
  const [height, setHeight] = useState<number | undefined>();
  const current = page.versions[version] ?? page.versions.at(-1)!;
  return <>
    <div className="page-version-bar" role="group" aria-label="Page versions">
      <button type="button" className="btn btn-small btn-ghost" disabled={version === 0} aria-label="Previous page version" onClick={() => { onVersion(version - 1); setHeight(undefined); }}>Previous</button>
      <span>Version {version + 1} of {page.versions.length} ({current.source === "chat" ? "Chat" : current.source === "routine" ? "Routine" : "Room"})</span>
      <button type="button" className="btn btn-small btn-ghost" disabled={version >= page.versions.length - 1} aria-label="Next page version" onClick={() => { onVersion(version + 1); setHeight(undefined); }}>Next</button>
    </div>
    <div className="html-render page-version-frame" style={{ height: htmlRenderFrameHeight(current, width, height) }}>
      <HtmlRenderDocument key={current.id} src={`${documentUrl(page.owner, current.id, guest)}${htmlRenderThemeFragment(readTheme())}`} title={`${page.title}, version ${version + 1}`} onWidth={setWidth} onContentHeight={setHeight} />
    </div>
  </>;
}

export function PinnedPageDialog({ page, onClose, onChanged, guest = false }: {
  page: PinnedPageView;
  onClose?: () => void;
  onChanged?: (changed: PinnedPageView | null) => void;
  guest?: boolean;
}) {
  const [version, setVersion] = useState(page.versions.length - 1);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [link, setLink] = useState<string | null>(null);
  const act = async (action: { kind: "unpin" } | { kind: "share" } | { kind: "revoke"; guestId: string }) => {
    if (guest) return;
    setBusy(true); setError(null);
    try {
      const out = await pageAction(page.owner, page.renderId, action);
      if (action.kind === "share" && out) setLink(`${location.origin}${out.url}`);
      onChanged?.(action.kind === "unpin" ? null : { ...page, guests: action.kind === "share" ? [...page.guests] : page.guests.filter((row) => row.id !== action.guestId) });
    } catch (cause) { setError(cause instanceof Error ? cause.message : String(cause)); }
    finally { setBusy(false); }
  };
  const body = <section className="page-view" aria-label={`Pinned page ${page.title}`}>
    <p className="page-owner-line">{page.owner.kind === "bot" ? "Bot" : "Room"} page{guest ? "Public guest link; read-only" : ""}</p>
    <PageVersionFrame page={page} version={version} onVersion={setVersion} guest={guest} />
    {link ? <label className="page-guest-url">Guest link for 24 hours<input readOnly value={link} onFocus={(e) => e.currentTarget.select()} aria-label="Page guest URL" /></label> : null}
    {error ? <p className="notice notice-error" role="alert">{error}</p> : null}
    {!guest ? <div className="dialog-actions">
      <button type="button" className="btn btn-danger btn-small" disabled={busy} onClick={() => void act({ kind: "unpin" })}>Unpin page</button>
      <button type="button" className="btn btn-small" disabled={busy} onClick={() => void act({ kind: "share" })}>Share as guest link</button>
    </div> : null}
    {!guest && page.guests.length > 0 ? <ul className="page-guest-links" aria-label="Guest links">
      {page.guests.map((link) => <li key={link.id}>
        <span>{link.claimed ? "Claimed" : "Unused"}; expires {new Date(link.expiresAt).toLocaleString()}</span>
        <button type="button" className="btn btn-small btn-ghost" aria-label={`Revoke guest link ${link.id}`} disabled={busy} onClick={() => void act({ kind: "revoke", guestId: link.id })}>Revoke</button>
      </li>)}
    </ul> : null}
  </section>;
  if (guest) return body;
  return <Dialog title={page.title} onClose={onClose ?? (() => undefined)} className="page-dialog">{body}<div className="dialog-actions"><button type="button" className="btn btn-quiet" onClick={onClose}>Close</button></div></Dialog>;
}
