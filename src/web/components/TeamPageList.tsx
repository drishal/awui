// Team's pinned pages for one bot or room: existing sidebar rows with a page
// caption and version count. The app's one list owns fetching; this only draws it.
import type { PinnedPageView } from "../../shared/protocol.js";

export function TeamPageList({ pages, error, onOpen }: {
  pages: PinnedPageView[] | null;
  error: string | null;
  onOpen: (page: PinnedPageView) => void;
}) {
  if (error) return <p className="team-bot-quiet" role="alert">{error}</p>;
  if (pages === null || pages.length === 0) return null;
  return <ul className="session-sublist team-pages" aria-label="Pinned pages">
    {pages.map((page) => <li className="team-thread team-page" key={page.renderId}>
      <button type="button" className="session" aria-label={`Open pinned page ${page.title}`} onClick={() => onOpen(page)}>
        <span className="session-body has-sub">
          <span className="session-title-line"><span className="session-title">{page.title}</span></span>
          <span className="session-sub">{page.versions.length} version{page.versions.length === 1 ? "" : "s"}{page.guests.length > 0 ? " shared" : ""}</span>
        </span>
      </button>
    </li>)}
  </ul>;
}
