// A project's icon in the sidebar, in three layers, the first that says something wins on the badge:
//   - the person's pick (a glyph or up to two characters, and a hue), kept here for every device (project-icons.json);
//   - the repository's own logo, a raster file at a few well-known places (never an SVG: one served from this
//     origin could run script), checked by its magic bytes and confined to the project's real folder;
//   - what the folder holds, from one marker file (flake.nix, package.json, Cargo.toml, …) or where it is
//     (the home folder, an agent's own folder), which picks a glyph; the hue stays the sidebar's.
// Detection only stats a handful of names at the folder's top, never walks it, and is cached per folder.
import { promises as fs } from "node:fs";
import path from "node:path";
import { PROJECT_GLYPHS, type ProjectGlyph, type ProjectIcon, type ProjectIconPick } from "../shared/protocol.js";
import { isObj, readJson, writeJson } from "./state-file.js";

/** How many picks the store keeps; a person has tens of projects, not thousands. */
const MAX_PICKS = 500;
/** How long a folder's detection is trusted before it is read again (a new flake.nix, a logo added). */
const DETECT_TTL_MS = 5 * 60_000;
/** A logo past this is not a sidebar icon. */
export const MAX_LOGO_BYTES = 256 * 1024;

/** Where a repository keeps a small square logo, most specific first. Raster only (see the header). */
const LOGO_CANDIDATES = [
  "icon.png",
  "logo.png",
  ".github/logo.png",
  ".github/icon.png",
  "assets/icon.png",
  "assets/logo.png",
  "design/icon.png",
  "public/favicon.png",
  "public/icon.png",
  "public/logo.png",
  "public/apple-touch-icon.png",
  "static/favicon.png",
  "src/web/public/icon-192.png",
  "favicon.png",
  "favicon.ico",
  "public/favicon.ico",
];

/** An agent's own folder by its name: Pi's gets its own mark, the rest the robot. */
const AGENT_FOLDERS: Record<string, ProjectGlyph> = { ".pi": "pi", ".omp": "pi", ".claude": "bot", ".codex": "bot", ".hermes": "bot", ".opencode": "bot", ".dsh": "bot", ".grok": "bot" };

/** Marker files at a folder's top, and the glyph each says, first match wins. */
const MARKERS: Array<[string[], ProjectGlyph]> = [
  [["flake.nix", "default.nix", "shell.nix", "devenv.nix"], "nix"],
  [["Cargo.toml"], "gear"],
  [["go.mod"], "box"],
  [["pyproject.toml", "setup.py", "requirements.txt", "uv.lock"], "python"],
  [["package.json", "deno.json", "bun.lock"], "braces"],
  [["mkdocs.yml", "book.toml", ".obsidian"], "book"],
  [["index.html"], "globe"],
];

export interface LogoFile {
  file: string;
  type: string;
}

const MAGIC: Array<[number[], string]> = [
  [[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], "image/png"],
  [[0xff, 0xd8, 0xff], "image/jpeg"],
  [[0x00, 0x00, 0x01, 0x00], "image/x-icon"],
];

async function exists(file: string): Promise<boolean> {
  try {
    await fs.access(file);
    return true;
  } catch {
    return false;
  }
}

/** The raster type of a file's first bytes, or null: the name's extension is not trusted. */
export function rasterType(head: Uint8Array): string | null {
  for (const [bytes, type] of MAGIC) if (bytes.every((b, i) => head[i] === b)) return type;
  // WebP: "RIFF", a size, "WEBP".
  if (head.length >= 12 && String.fromCharCode(...head.slice(0, 4)) === "RIFF" && String.fromCharCode(...head.slice(8, 12)) === "WEBP") return "image/webp";
  return null;
}

/** The project's logo, when one of the candidates is a small raster file that really lives inside the project. */
export async function findLogo(root: string): Promise<LogoFile | null> {
  for (const rel of LOGO_CANDIDATES) {
    const file = path.join(root, rel);
    try {
      const real = await fs.realpath(file);
      // A symlink out of the project is not the project's logo.
      if (real !== root && !real.startsWith(root + path.sep)) continue;
      const stat = await fs.stat(real);
      if (!stat.isFile() || stat.size === 0 || stat.size > MAX_LOGO_BYTES) continue;
      const handle = await fs.open(real, "r");
      try {
        const head = new Uint8Array(12);
        await handle.read(head, 0, 12, 0);
        const type = rasterType(head);
        if (type) return { file: real, type };
      } finally {
        await handle.close();
      }
    } catch {
      // Not there, or not readable: the next candidate.
    }
  }
  return null;
}

/** What a folder holds, as a glyph: its place (home, an agent's folder) first, then its first marker file. */
export async function detectKind(root: string, home: string): Promise<ProjectGlyph | null> {
  if (home && path.resolve(root) === path.resolve(home)) return "home";
  const agent = AGENT_FOLDERS[path.basename(root)];
  if (agent) return agent;
  for (const [names, glyph] of MARKERS) {
    const found = await Promise.all(names.map((name) => exists(path.join(root, name))));
    if (found.some(Boolean)) return glyph;
  }
  return null;
}

function cleanPick(raw: unknown): ProjectIconPick | null {
  if (!isObj(raw)) return null;
  const pick: ProjectIconPick = {};
  if (typeof raw.glyph === "string" && (PROJECT_GLYPHS as readonly string[]).includes(raw.glyph)) pick.glyph = raw.glyph as ProjectGlyph;
  else if (typeof raw.text === "string" && raw.text.trim()) pick.text = [...raw.text.trim()].slice(0, 2).join("");
  if (typeof raw.hue === "number" && Number.isInteger(raw.hue) && raw.hue >= 1 && raw.hue <= 6) pick.hue = raw.hue as ProjectIconPick["hue"];
  return pick.glyph || pick.text || pick.hue ? pick : null;
}

export class ProjectIcons {
  private picks = new Map<string, ProjectIconPick>();
  private detected = new Map<string, { at: number; kind: ProjectGlyph | null; logo: LogoFile | null }>();

  private constructor(
    private readonly file: string | null,
    private readonly home: string,
  ) {}

  static inMemory(home = ""): ProjectIcons {
    return new ProjectIcons(null, home);
  }

  static async open(stateDir: string, home: string): Promise<ProjectIcons> {
    const store = new ProjectIcons(path.join(stateDir, "project-icons.json"), home);
    const raw = await readJson(store.file);
    const picks = isObj(raw) && isObj(raw.picks) ? raw.picks : {};
    for (const [id, value] of Object.entries(picks).slice(0, MAX_PICKS)) {
      const pick = cleanPick(value);
      if (pick) store.picks.set(id.slice(0, 64), pick);
    }
    return store;
  }

  private async detect(root: string, now: number) {
    const cached = this.detected.get(root);
    if (cached && now - cached.at < DETECT_TTL_MS) return cached;
    const [kind, logo] = await Promise.all([detectKind(root, this.home), findLogo(root)]);
    const entry = { at: now, kind, logo };
    this.detected.set(root, entry);
    return entry;
  }

  /** A project's icon: the pick, the logo, the kind; null when it has none of them (the badge draws its letter). */
  async iconOf(ws: { id: string; path: string }, now = Date.now()): Promise<ProjectIcon | null> {
    const { kind, logo } = await this.detect(ws.path, now);
    const pick = this.picks.get(ws.id);
    const icon: ProjectIcon = { ...(kind ? { kind } : {}), ...(logo ? { logo: true as const } : {}), ...(pick ? { pick } : {}) };
    return Object.keys(icon).length > 0 ? icon : null;
  }

  /** The logo file to serve, re-checked through detection (the cache), or null. */
  async logoOf(root: string, now = Date.now()): Promise<LogoFile | null> {
    return (await this.detect(root, now)).logo;
  }

  /** Set (or with null, clear) a project's pick. */
  async setPick(id: string, pick: ProjectIconPick | null): Promise<ProjectIconPick | null> {
    const clean = pick ? cleanPick(pick) : null;
    if (clean) {
      if (!this.picks.has(id) && this.picks.size >= MAX_PICKS) {
        // The oldest pick makes room: Map keeps insertion order.
        const first = this.picks.keys().next().value;
        if (first !== undefined) this.picks.delete(first);
      }
      this.picks.delete(id);
      this.picks.set(id, clean);
    } else this.picks.delete(id);
    await writeJson(this.file, { picks: Object.fromEntries(this.picks) });
    return clean;
  }
}
