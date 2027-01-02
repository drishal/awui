import { useRef, type MouseEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { IconSidebar } from "../icons.js";
import { useMenuKeys } from "../menu-focus.js";

export type SidebarAction = { shown: boolean; toggle: () => void };

export function tabAnchor(event: MouseEvent<HTMLElement>, key: string) {
  event.preventDefault();
  const opener = event.currentTarget;
  const rect = opener.getBoundingClientRect();
  const keyed = event.clientX === 0 && event.clientY === 0;
  return { key, opener, x: keyed ? rect.left : event.clientX, y: keyed ? rect.bottom : event.clientY };
}

/** Both strips use the same menu, outside the scrolling strip and the split pane's clipping boundary. */
export function TabMenu({ anchor, title, close, sidebar, children }: {
  anchor: ReturnType<typeof tabAnchor>;
  title: string;
  close: () => void;
  sidebar: SidebarAction | undefined;
  children?: ReactNode;
}) {
  const list = useRef<HTMLUListElement>(null);
  const opener = useRef(anchor.opener);
  const keys = useMenuKeys(list, { open: true, close, opener });
  return createPortal(
    <>
      <div className="menu-backdrop" onClick={close} onContextMenu={(e) => { e.preventDefault(); close(); }} aria-hidden="true" />
      <ul ref={list} className="menu-list row-menu tab-menu" role="menu" aria-label={`Tab ${title}`}
        style={{ left: Math.max(8, Math.min(anchor.x, window.innerWidth - 220)), top: Math.min(anchor.y + 4, window.innerHeight - 180), right: "auto" }}
        onKeyDown={keys.onKeyDown}>
        {sidebar ? (
          <li role="none">
            <button type="button" role="menuitem" onClick={() => { sidebar.toggle(); close(); anchor.opener.focus(); }}>
              <IconSidebar size={14} /> {sidebar.shown ? "Hide from sidebar" : "Show in sidebar"}
            </button>
          </li>
        ) : null}
        {children}
      </ul>
    </>, document.body,
  );
}
