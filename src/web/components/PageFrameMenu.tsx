// A rendered page's one owner menu. The visible shell supplies bot/room choices;
// choosing one pins or opens the matching existing page, instead of duplicating it.
import { useRef, useState } from "react";
import { usePageActions } from "../page-actions.js";
import type { PageOwner } from "../../shared/protocol.js";
import { useDismiss } from "../hooks.js";

export function PageFrameMenu({ title, renderId }: { title: string; renderId: string }) {
  const actions = usePageActions();
  const root = useRef<HTMLSpanElement>(null);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useDismiss(root, open, () => setOpen(false), { escape: true });
  if (!actions || actions.targets.length === 0) return null;
  const pick = async (owner: PageOwner) => {
    setBusy(true); setError(null); setOpen(false);
    try { await actions.pin(owner, renderId); }
    catch (cause) { setError(cause instanceof Error ? cause.message : String(cause)); }
    finally { setBusy(false); }
  };
  return <span className="page-pin-anchor" ref={root}>
    <button type="button" className="btn btn-small btn-ghost" aria-haspopup="menu" aria-expanded={open} disabled={busy} onClick={() => setOpen(!open)}>Pin page</button>
    {open ? <ul className="menu-list page-pin-menu" role="menu" aria-label={`Pin ${title} to`}>
      {actions.targets.map(({ owner, label }) => <li role="none" key={`${owner.kind}:${owner.id}`}>
        <button type="button" role="menuitem" onClick={() => void pick(owner)}>Pin to {label}</button>
      </li>)}
    </ul> : null}
    {error ? <span className="page-pin-error" role="alert">{error}</span> : null}
  </span>;
}
