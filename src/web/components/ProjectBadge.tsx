// The folder row's badge, the first of these that says something: the person's pick (a glyph or a letter or two,
// in the hue they chose), the repository's own logo, the glyph of what the folder holds (a Nix flake, a package,
// the home folder, …), else its monogram letter. A glyph or letter wears the sidebar's hue for the folder unless
// the pick chose one, so neighbours keep apart (project-badge.ts); a logo wears its own colours.
import { useState } from "react";
import { projectMonogram, type ProjectMonogram } from "../project-badge.js";
import { useProjectIcons } from "../project-icons.js";
import type { ProjectIcon } from "../../shared/protocol.js";
import { ProjectGlyph } from "./ProjectGlyph.js";

/** What a badge draws for an icon, and in which hue (null: the sidebar's own slot). */
export function badgeFace(icon: ProjectIcon | undefined): { kind: "text"; text: string } | { kind: "glyph"; glyph: NonNullable<ProjectIcon["kind"]> } | { kind: "logo" } | null {
  if (icon?.pick?.text) return { kind: "text", text: icon.pick.text };
  if (icon?.pick?.glyph) return { kind: "glyph", glyph: icon.pick.glyph };
  if (icon?.logo) return { kind: "logo" };
  if (icon?.kind) return { kind: "glyph", glyph: icon.kind };
  return null;
}

/**
 * `slot` is the hue the sidebar worked out for the whole set of projects (project-badge.ts's `projectSlots`), so
 * no two folders beside each other wear one; without it the badge takes the hue of its name alone. `preview`
 * draws an icon that is not saved yet (the picker's).
 */
export function ProjectBadge({ id, name, size = 16, slot: given, preview }: { id?: string; name: string; size?: number; slot?: ProjectMonogram["slot"]; preview?: ProjectIcon | null }) {
  const icons = useProjectIcons();
  const icon = preview !== undefined ? (preview ?? undefined) : id === undefined ? undefined : icons[id];
  const { letter, slot } = projectMonogram(name);
  const [broken, setBroken] = useState(false);
  let face = badgeFace(icon);
  // A logo that would not load falls back to what the folder holds, then to its letter.
  if (face?.kind === "logo" && (broken || id === undefined)) face = icon?.kind ? { kind: "glyph", glyph: icon.kind } : null;
  const hue = icon?.pick?.hue ?? given ?? slot;
  // The glyph fills most of the badge: at 16px a smaller one read as a speck beside the letters it replaced.
  const glyphSize = Math.round(size * 0.8);
  return (
    // `data-face` says what it draws: a glyph and text are set a touch larger than a letter, a logo fills it (sidebar.css).
    <span className="project-badge" aria-hidden="true" data-slot={hue} data-face={face?.kind ?? "letter"} style={{ width: size, height: size }}>
      {face?.kind === "logo" ? (
        <img src={`/api/workspaces/${encodeURIComponent(id as string)}/logo`} alt="" width={size} height={size} draggable={false} onError={() => setBroken(true)} />
      ) : face?.kind === "glyph" ? (
        <ProjectGlyph glyph={face.glyph} size={glyphSize} />
      ) : face?.kind === "text" ? (
        face.text
      ) : (
        letter
      )}
    </span>
  );
}
