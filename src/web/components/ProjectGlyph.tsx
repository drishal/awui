// The glyphs a project's badge can draw (protocol.ts's PROJECT_GLYPHS): one per kind the server detects from a
// folder (a Nix flake, a JavaScript package, a Rust crate, the home folder, an agent's own folder, …) and a few
// more a person can pick. Drawn here like the app's other icons (icons.tsx: 16-unit strokes in currentColor),
// never fetched, so a theme recolours them and no file from a project is ever run as an SVG.
import type { ProjectGlyph as Glyph } from "../../shared/protocol.js";

const PATHS: Record<Glyph, string> = {
  folder: "M2.5 4.5a1 1 0 0 1 1-1h3l1.5 1.5h4.5a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1z",
  nix: "M8 1.75v12.5M2.6 4.9l10.8 6.2M2.6 11.1l10.8-6.2M6.35 2.75 8 4.1l1.65-1.35M6.35 13.25 8 11.9l1.65 1.35M2.4 6.9l2.05-.75-.35-2.1M13.6 9.1l-2.05.75.35 2.1M2.4 9.1l2.05.75-.35 2.1M13.6 6.9l-2.05-.75.35-2.1",
  home: "M2.5 7.5 8 3l5.5 4.5M4 6.5V13h8V6.5M6.75 13V9.5h2.5V13",
  braces: "M5.5 2.5H5a1.5 1.5 0 0 0-1.5 1.5v2.25L2.5 8l1 1.75V12A1.5 1.5 0 0 0 5 13.5h.5M10.5 2.5h.5A1.5 1.5 0 0 1 12.5 4v2.25L13.5 8l-1 1.75V12a1.5 1.5 0 0 1-1.5 1.5h-.5",
  gear: "M8 4.25a3.75 3.75 0 1 0 0 7.5 3.75 3.75 0 0 0 0-7.5M8 6.75a1.25 1.25 0 1 0 0 2.5 1.25 1.25 0 0 0 0-2.5M8 2v2.25M8 11.75V14M2 8h2.25M11.75 8H14M3.75 3.75l1.6 1.6M10.65 10.65l1.6 1.6M3.75 12.25l1.6-1.6M10.65 5.35l1.6-1.6",
  python: "M8 2.25c-2.4 0-2.75 1-2.75 2V5.75h3v.75H4.25c-1.15 0-2 .9-2 2.5s.85 2.5 2 2.5h1v-1.6c0-1 .8-1.75 1.75-1.75h2.25c1 0 1.75-.8 1.75-1.75V4.25c0-1-.75-2-3-2ZM8 13.75c2.4 0 2.75-1 2.75-2v-1.5h-3V9.5h4c1.15 0 2-.9 2-2.5",
  box: "M2.75 5 8 2.5 13.25 5v6L8 13.5 2.75 11zM2.75 5 8 7.5 13.25 5M8 7.5v6",
  globe: "M8 2.25a5.75 5.75 0 1 0 0 11.5A5.75 5.75 0 0 0 8 2.25M2.25 8h11.5M8 2.25c1.75 1.6 2.6 3.5 2.6 5.75S9.75 12.15 8 13.75C6.25 12.15 5.4 10.25 5.4 8S6.25 3.85 8 2.25",
  terminal: "M2.5 3.5h11v9h-11zM5 6.5 7 8l-2 1.5M8.5 10H11",
  book: "M3 3.5h4a1.5 1.5 0 0 1 1 .4 1.5 1.5 0 0 1 1-.4h4v9H9a1 1 0 0 0-1 1 1 1 0 0 0-1-1H3zM8 3.9v9.6",
  bot: "M3 5.5h10v7.5H3zM8 2.75V5.5M6 9h.01M10 9h.01M1.75 8.5v2M14.25 8.5v2",
  pi: "M3 4.75h10M6 4.75V13M10.25 4.75v6.75a1.5 1.5 0 0 0 2.25 1.3",
  flask: "M6.25 2.5h3.5M6.75 2.5v4L3.2 12.4A.75.75 0 0 0 3.85 13.5h8.3a.75.75 0 0 0 .65-1.1L9.25 6.5v-4M4.75 10h6.5",
  palette: "M8 2.25a5.75 5.75 0 0 0 0 11.5c.8 0 1.25-.55 1.25-1.15 0-.9-.75-1.1-.75-1.85 0-.6.5-1 1.1-1h1.65a2.5 2.5 0 0 0 2.5-2.5c0-2.75-2.6-5-5.75-5M5 7h.01M6.75 4.75h.01M9.5 4.75h.01",
  database: "M8 2.5c2.9 0 5 .8 5 1.75v7.5c0 .95-2.1 1.75-5 1.75s-5-.8-5-1.75v-7.5C3 3.3 5.1 2.5 8 2.5ZM3 4.25c0 .95 2.1 1.75 5 1.75s5-.8 5-1.75M3 8c0 .95 2.1 1.75 5 1.75S13 8.95 13 8",
  spark: "M8 2v3M8 11v3M2 8h3M11 8h3M3.75 3.75l2.1 2.1M10.15 10.15l2.1 2.1M3.75 12.25l2.1-2.1M10.15 5.85l2.1-2.1",
};

/** What each glyph is, in words: the picker's names, so a screen reader hears the choice. */
export const GLYPH_NAMES: Record<Glyph, string> = {
  folder: "Folder",
  nix: "Nix",
  home: "Home",
  braces: "Code",
  gear: "Gear",
  python: "Python",
  box: "Package",
  globe: "Web",
  terminal: "Terminal",
  book: "Notes",
  bot: "Agent",
  pi: "Pi",
  flask: "Lab",
  palette: "Design",
  database: "Data",
  spark: "Spark",
};

export function ProjectGlyph({ glyph, size = 12 }: { glyph: Glyph; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth={1.6} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={PATHS[glyph]} />
    </svg>
  );
}
