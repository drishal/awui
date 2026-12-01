// The sidebar's Recent / Projects / Team choice belongs beside search, not inside Filters.
// Its choices are a menu with roving keys; the trigger names the effective view (a coding scope draws
// Recent even when Team is saved), and Team is offered only in the Awui scope, the one it lists.
import { useRef, useState } from "react";
import type { HarnessStatus } from "../../shared/protocol.js";
import { IconCheck, IconChevronDown } from "../icons.js";
import { effectiveSidebarView, useSidebarView, type SidebarView } from "../sidebar-view.js";
import { useMenuKeys } from "../menu-focus.js";
import { useDismiss } from "../hooks.js";

const LABEL: Record<SidebarView, string> = { recent: "Recent", projects: "Projects", team: "Team" };

export function SidebarViewMenu({ harnessId, harnesses }: { harnessId: string | null; harnesses: HarnessStatus[] }) {
  const root = useRef<HTMLSpanElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLUListElement>(null);
  const [at, setAt] = useState<DOMRect | null>(null);
  const [saved, setView] = useSidebarView();
  const view = effectiveSidebarView(saved, harnessId, harnesses);
  // Team is the Awui scope's own list: a coding harness has no bots or rooms of its own to show.
  const options: SidebarView[] = harnessId === "awui" ? ["recent", "projects", "team"] : ["recent", "projects"];
  useDismiss(root, at !== null, () => setAt(null));
  const keys = useMenuKeys(menu, { open: at !== null, close: () => setAt(null), opener: button });
  const pick = (next: SidebarView) => {
    setView(next);
    setAt(null);
    button.current?.focus();
  };
  return (
    <span className="sidebar-view-control" ref={root}>
      <button
        ref={button}
        type="button"
        className="view-switch"
        aria-label={`Sidebar view: ${LABEL[view]}`}
        aria-haspopup="menu"
        aria-expanded={at !== null}
        onClick={() => setAt(at ? null : button.current?.getBoundingClientRect() ?? null)}
      >
        <span>{LABEL[view]}</span>
        <IconChevronDown size={12} />
      </button>
      {at ? (
        <>
          <div className="menu-backdrop" onClick={() => setAt(null)} aria-hidden="true" />
          <ul
            ref={menu}
            className="menu-list view-menu"
            role="menu"
            aria-label="Sidebar view"
            style={{ top: at.bottom + 4, right: Math.max(8, window.innerWidth - at.right), left: "auto" }}
            onKeyDown={keys.onKeyDown}
          >
            {options.map((option) => (
              <li key={option} role="none">
                <button type="button" role="menuitemradio" aria-checked={view === option} onClick={() => pick(option)}>
                  <span>{LABEL[option]}</span>
                  {view === option ? <IconCheck size={13} /> : <span className="view-menu-check" aria-hidden="true" />}
                </button>
              </li>
            ))}
          </ul>
        </>
      ) : null}
    </span>
  );
}
