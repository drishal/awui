// The readable outline inside Conversation. It owns only presentation; its
// callback walks the transcript's established anchor/scroll ownership. Never
// overlays a tool Close control or steals Ctrl+arrow keyboard selection.
import { useRef, useState } from "react";
import { useDismiss } from "../hooks.js";
import type { Chapter } from "../chapters.js";
import { IconChevronRight, IconSidebar, IconX } from "../icons.js";
import { Dialog } from "./Dialog.js";
import { coarse } from "../gestures.js";

export function ChapterOutline({ items, onPick }: { items: Chapter[]; onPick: (chapter: Chapter) => void }) {
  const [open, setOpen] = useState(false);
  const scope = useRef<HTMLDivElement>(null);
  useDismiss(scope, open, () => setOpen(false), { escape: true });
  if (items.length < 3) return null;
  const content = <nav className="chapter-list" aria-label="Conversation chapters">
    {items.map(chapter => <button type="button" className={`chapter-entry is-${chapter.status}`} key={chapter.id} onClick={() => { setOpen(false); onPick(chapter); }}>
      <span className="chapter-number">{String(chapter.ordinal).padStart(2, "0")}</span>
      <span className="chapter-copy"><span className="chapter-label">{chapter.label}</span><span className="chapter-status">{chapter.detail}</span></span>
      <IconChevronRight size={14} />
    </button>)}
  </nav>;
  return <div className="chapter-scope" ref={scope}>
    <button type="button" className={`chapter-opener${open ? " is-open" : ""}`} aria-label="Conversation chapters" aria-expanded={open} title="Jump to a prompt in this conversation" onClick={() => setOpen(v => !v)}><IconSidebar size={17} /><span>{items.length}</span><span className="chapter-opener-word">Chapters</span></button>
    {open && coarse() ? <Dialog title="Chapters" onClose={() => setOpen(false)} className="chapter-dialog">
      <p className="chapter-intro">Jump to the work behind each of your requests.</p>
      {content}
    </Dialog> : open ? <>
      <aside className="chapter-popover" aria-label="Chapters in this conversation">
        <div className="chapter-head"><h2>Chapters</h2><button type="button" className="icon-btn" aria-label="Close chapters" onClick={() => setOpen(false)}><IconX size={14} /></button></div>
        <p className="chapter-intro">One chapter for each of your requests. Jump to the work itself, not a generated summary.</p>
        {content}
      </aside>
    </> : null}
  </div>;
}
