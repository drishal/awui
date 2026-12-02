// "Set an icon…" for a project: a glyph from the badge's own set, or a letter or two (an emoji works), in one of the
// theme's badge hues, previewed in the badge itself before it is saved. The pick is the server's (every device shows
// it); "Use automatic" drops it, and the badge goes back to the repo's logo, what the folder holds, or its letter.
import { useState } from "react";
import { PROJECT_GLYPHS, PROJECT_HUES, type ProjectGlyph as Glyph, type ProjectHue, type ProjectIcon, type ProjectIconPick } from "../../shared/protocol.js";
import { errorText } from "../api.js";
import { setProjectIcon } from "../project-icons.js";
import type { ProjectMonogram } from "../project-badge.js";
import { Dialog } from "./Dialog.js";
import { ProjectBadge } from "./ProjectBadge.js";
import { GLYPH_NAMES, ProjectGlyph } from "./ProjectGlyph.js";

/** The swatches' names: a base16 theme recolours every badge hue (tokens.css's --badge-1..6), so a colour word would lie. */
const HUE_NAMES: Record<ProjectHue, string> = { 1: "Colour 1", 2: "Colour 2", 3: "Colour 3", 4: "Colour 4", 5: "Colour 5", 6: "Colour 6" };

export function ProjectIconDialog({ id, name, path, icon, slot, onClose }: { id: string; name: string; path: string; icon: ProjectIcon | undefined; slot?: ProjectMonogram["slot"]; onClose: () => void }) {
  const [glyph, setGlyph] = useState<Glyph | null>(icon?.pick?.glyph ?? null);
  const [text, setText] = useState(icon?.pick?.text ?? "");
  const [hue, setHue] = useState<ProjectHue | null>(icon?.pick?.hue ?? null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const typed = [...text.trim()].slice(0, 2).join("");
  const pick: ProjectIconPick | null = typed ? { text: typed, ...(hue ? { hue } : {}) } : glyph ? { glyph, ...(hue ? { hue } : {}) } : hue ? { hue } : null;
  // The badge as it will be: the pick over what the server found (the logo, the folder's kind).
  const preview: ProjectIcon = { ...(icon?.kind ? { kind: icon.kind } : {}), ...(icon?.logo ? { logo: true as const } : {}), ...(pick ? { pick } : {}) };
  const auto = icon?.logo ? "its logo" : icon?.kind ? GLYPH_NAMES[icon.kind].toLowerCase() : "its first letter";
  const run = async (next: ProjectIconPick | null) => {
    setBusy(true);
    setError(null);
    try {
      await setProjectIcon(id, next);
      onClose();
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  };
  return (
    <Dialog title={`Icon for ${name}`} onClose={onClose} className="icon-dialog">
      <form
        className="icon-form"
        onSubmit={(e) => {
          e.preventDefault();
          void run(pick);
        }}
      >
        <div className="icon-preview">
          <ProjectBadge id={id} name={name} size={32} slot={slot} preview={preview} />
          <span className="icon-preview-text">
            <strong>{name}</strong>
            <span className="muted">{path} · automatic: {auto}</span>
          </span>
        </div>
        <fieldset className="icon-field">
          <legend>Glyph</legend>
          <div className="icon-glyphs" role="radiogroup" aria-label="Glyph">
            {PROJECT_GLYPHS.map((g) => (
              <button
                key={g}
                type="button"
                role="radio"
                aria-checked={!typed && glyph === g}
                aria-label={GLYPH_NAMES[g]}
                title={GLYPH_NAMES[g]}
                className="icon-glyph"
                data-slot={hue ?? slot ?? 1}
                onClick={() => {
                  setGlyph(glyph === g ? null : g);
                  setText("");
                }}
              >
                <ProjectGlyph glyph={g} size={15} />
              </button>
            ))}
          </div>
        </fieldset>
        <label className="icon-text">
          <span>Or a letter or emoji</span>
          <input
            className="input icon-input"
            value={text}
            maxLength={16}
            placeholder="Aa"
            onChange={(e) => {
              setText(e.target.value);
              if (e.target.value.trim()) setGlyph(null);
            }}
          />
        </label>
        <fieldset className="icon-field">
          <legend>Colour</legend>
          <div className="icon-hues" role="radiogroup" aria-label="Colour">
            <button type="button" role="radio" aria-checked={hue === null} className="icon-hue is-auto" title="The sidebar's own colour" aria-label="Automatic colour" onClick={() => setHue(null)}>
              A
            </button>
            {PROJECT_HUES.map((h) => (
              <button key={h} type="button" role="radio" aria-checked={hue === h} aria-label={HUE_NAMES[h]} title={HUE_NAMES[h]} className="icon-hue" data-slot={h} onClick={() => setHue(h)} />
            ))}
          </div>
        </fieldset>
        {error ? <p className="notice notice-error" role="alert">{error}</p> : null}
        <div className="dialog-actions">
          <button type="button" className="btn btn-ghost" disabled={busy || !icon?.pick} onClick={() => void run(null)}>
            Use automatic
          </button>
          <button type="submit" className="btn btn-primary" disabled={busy}>
            Save
          </button>
        </div>
      </form>
    </Dialog>
  );
}
