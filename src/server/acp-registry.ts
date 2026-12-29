// The Settings dialog's ACP agent list: the ACP Registry's own catalogue, for the "Add an ACP
// agent" dialog. It is fetched only when that dialog asks (never at startup), validated entry by
// entry so one malformed agent cannot empty the list, and kept in the state folder so the next ask
// within a day, or an ask that cannot reach the CDN, answers from disk instead. The registry's
// icons are proxied through this server because the page's `img-src` allows only itself.
import { promises as fs } from "node:fs";
import path from "node:path";
import { z } from "zod";
import { ACP_AGENT_ID, type AcpRegistryAgent, type AcpRegistryLaunch, type AcpRegistryResponse } from "../shared/protocol.js";
import { isObj, readJson, writeJson } from "./state-file.js";

/** The registry file the ACP project publishes; `/latest/` moves with its version. */
export const REGISTRY_URL = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
/** The only host an icon may come from: the URL is checked again at fetch time, never trusted from the file. */
export const REGISTRY_ICON_HOST = "cdn.agentclientprotocol.com";
export const REGISTRY_ICON_PREFIX = "/api/settings/acp/registry/icons/";
/** One fetch's whole budget: a slow CDN is a failed fetch, not a dialog that never opens. */
export const REGISTRY_TIMEOUT_MS = 8_000;
/** The registry file's cap (it is ~75 KB now); a body past this is refused, not read to the end. */
export const REGISTRY_MAX_BYTES = 1024 * 1024;
/** How long a fetched list is served without asking again. */
export const REGISTRY_FRESH_MS = 24 * 60 * 60 * 1000;
/** One icon's cap; a registry mark is a 16 px glyph, a few KB. */
export const ICON_MAX_BYTES = 64 * 1024;

const ICON_CSP = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

/**
 * The parts of a registry entry this server uses. Unknown keys are dropped, and a wrong type in a
 * field this shape names makes only that entry unusable (never the whole file).
 */
const rawLaunchSchema = z.object({
  package: z.string().min(1).max(256),
  args: z.array(z.string().max(4096)).max(64).optional(),
  env: z.record(z.string().max(128), z.string().max(4096)).optional(),
});

const rawAgentSchema = z.object({
  id: z.string(),
  name: z.string(),
  description: z.string().optional(),
  version: z.string().optional(),
  license: z.string().optional(),
  website: z.string().optional(),
  repository: z.string().optional(),
  icon: z.string().optional(),
  distribution: z
    .object({
      npx: rawLaunchSchema.optional(),
      uvx: rawLaunchSchema.optional(),
      // Keyed by platform, and the chosen platform's block is checked on its own (see launchOf).
      binary: z.record(z.string(), z.unknown()).optional(),
    })
    .optional(),
});

type RawAgent = z.infer<typeof rawAgentSchema>;

/** One platform's archive entry: `cmd` is the program inside the archive ("./amp-acp", "amp-acp.exe"). */
const binaryLaunchSchema = z.object({
  cmd: z.string().min(1).max(255),
  args: z.array(z.string().max(4096)).max(64).optional(),
});

const registryFileSchema = z.object({ agents: z.array(z.unknown()) });

/** The registry's own keys for a platform and architecture, which are what its binary blocks are keyed by. */
export type RegistryPlatform = "linux-x86_64" | "linux-aarch64" | "darwin-x86_64" | "darwin-aarch64" | "windows-x86_64";

/** This process's registry key, or null on a platform/architecture the registry names nothing for. */
export function platformKey(platform: string = process.platform, arch: string = process.arch): RegistryPlatform | null {
  const cpu = arch === "arm64" ? "aarch64" : arch === "x64" ? "x86_64" : null;
  if (!cpu) return null;
  if (platform === "linux" || platform === "darwin") return `${platform}-${cpu}`;
  if (platform === "win32" && cpu === "x86_64") return "windows-x86_64";
  return null;
}

/** A control, bidi, or line-separator character out, spaces collapsed: a registry string is one displayed line. */
function cleanText(value: string, max: number): string {
  return value
    .replace(/[\u0000-\u001f\u007f-\u009f\u200b-\u200f\u2028\u2029\u202a-\u202e\u2066-\u2069]+/g, " ")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, max)
    .trim();
}

/** An https URL only, canonical, bounded; anything else (http, a scheme a browser would not fetch) is dropped. */
function httpsUrl(value: string | undefined): string | null {
  if (!value) return null;
  try {
    const url = new URL(value.trim());
    if (url.protocol !== "https:") return null;
    const href = url.toString();
    return href.length <= 512 ? href : null;
  } catch {
    return null;
  }
}

/** The registry's icon URL, only when it is https on the registry's own CDN and nowhere else. */
export function registryIconUrl(value: string | undefined): string | null {
  const href = httpsUrl(value);
  if (!href) return null;
  try {
    return new URL(href).host === REGISTRY_ICON_HOST ? href : null;
  } catch {
    return null;
  }
}

/** The program a binary entry names, without the "./" or the folders an archive path may carry. */
export function binaryBasename(cmd: string): string | null {
  const base = cmd.trim().split(/[\\/]/).pop() ?? "";
  if (!base || base === "." || base === ".." || base.length > 255) return null;
  if (/[\u0000-\u001f\u007f]/.test(base)) return null;
  return base;
}

/** The fixed values an entry hands a launch; an env name the settings' own rule would refuse is dropped. */
function cleanEnv(env: Record<string, string> | undefined): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [name, value] of Object.entries(env ?? {})) {
    if (!/^[A-Za-z_][A-Za-z0-9_]{0,63}$/.test(name)) continue;
    const cleaned = value.replace(/[\u0000-\u001f\u007f-\u009f]+/g, " ").trim();
    if (cleaned.length > 0) out[name] = cleaned.slice(0, 1024);
  }
  return out;
}

/**
 * The command this server would start for one entry. npx is preferred to uvx, and both to a binary
 * archive: a binary is a program the user must install first, so it is named by basename only.
 */
function launchOf(distribution: RawAgent["distribution"], platform: RegistryPlatform | null): AcpRegistryLaunch | undefined {
  if (!distribution) return undefined;
  const npx = distribution.npx;
  if (npx) {
    const args = (npx.args ?? []).slice(0, 64);
    return { kind: "npx", command: "npx", args: ["-y", npx.package.trim(), ...args], env: cleanEnv(npx.env) };
  }
  const uvx = distribution.uvx;
  if (uvx) {
    const args = (uvx.args ?? []).slice(0, 64);
    return { kind: "uvx", command: "uvx", args: [uvx.package.trim(), ...args], env: cleanEnv(uvx.env) };
  }
  if (!platform || !distribution.binary) return undefined;
  const parsed = binaryLaunchSchema.safeParse(distribution.binary[platform]);
  if (!parsed.success) return undefined;
  const command = binaryBasename(parsed.data.cmd);
  if (!command) return undefined;
  return { kind: "binary", command, args: (parsed.data.args ?? []).slice(0, 64), env: {} };
}

/**
 * One registry entry as the dialog may use it, or null when it is not usable on this server
 * (no slug id, no name, or a field of the wrong type). An entry with no launch for this platform
 * is still listed: the row can be added by hand.
 */
export function normalizeRegistryAgent(raw: unknown, platform: RegistryPlatform | null): AcpRegistryAgent | null {
  const parsed = rawAgentSchema.safeParse(raw);
  if (!parsed.success) return null;
  const entry = parsed.data;
  const id = entry.id.trim();
  const name = cleanText(entry.name, 64);
  if (!ACP_AGENT_ID.test(id) || !name) return null;
  const homepage = httpsUrl(entry.website) ?? httpsUrl(entry.repository) ?? undefined;
  const iconUrl = registryIconUrl(entry.icon);
  const launch = launchOf(entry.distribution, platform);
  const agent: AcpRegistryAgent = {
    id,
    name,
    description: cleanText(entry.description ?? "", 200),
    version: cleanText(entry.version ?? "", 32),
  };
  if (launch) agent.launch = launch;
  const license = cleanText(entry.license ?? "", 64);
  if (license) agent.license = license;
  if (homepage) agent.homepage = homepage;
  if (iconUrl) agent.icon = `${REGISTRY_ICON_PREFIX}${id}.svg`;
  return agent;
}

/** Elements and attributes an icon served from this origin must not carry (the page would run them). */
const UNSAFE_SVG = /<script|<foreignobject|\son\w+=|javascript:|href="http|href='http|<iframe|<embed|<object|@import/i;

/** Anything an SVG may open with before its root element: a byte order mark, a prolog, comments, a doctype. */
const SVG_LEADING = /^(?:\uFEFF|\s|<\?xml[\s\S]*?\?>|<!--[\s\S]*?-->|<!doctype[^>]*>)+/i;

/**
 * Whether these bytes may be served as an icon: a real `<svg` root after the optional prolog, and
 * none of the elements or references that could run script from this origin. The page's CSP is no
 * help for an image, so this inspection is the check.
 */
export function safeRegistryIcon(bytes: Buffer | string): boolean {
  const text = typeof bytes === "string" ? bytes : bytes.toString("utf8");
  if (text.length === 0 || text.length > ICON_MAX_BYTES) return false;
  const root = text.replace(SVG_LEADING, "");
  if (!/^<svg[\s>]/i.test(root)) return false;
  return !UNSAFE_SVG.test(text);
}

/** A response body read up to a cap; null when the body is larger or the stream fails. */
export async function readCapped(res: Response, cap: number): Promise<Buffer | null> {
  const reader = res.body?.getReader();
  if (!reader) return null;
  const chunks: Uint8Array[] = [];
  let total = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (!value) continue;
      total += value.byteLength;
      if (total > cap) {
        await reader.cancel().catch(() => undefined);
        return null;
      }
      chunks.push(value);
    }
  } catch {
    return null;
  }
  return Buffer.concat(chunks);
}

/** The state folder's copy of the registry, and of each icon fetched beside it. */
interface CachedRegistry {
  fetchedAt: string;
  /** Validated registry entries, unnormalised: the platform's launch is read when a list is served. */
  agents: RawAgent[];
}

export interface AcpRegistryOptions {
  /** This process's platform (the registry's own key); the host's when absent. */
  platform?: RegistryPlatform | null;
  /** The clock, ISO timestamps and freshness (tests). */
  now?: () => number;
  /** The network call (tests); the global fetch when absent, resolved per call so a stub applies. */
  fetchImpl?: (url: string, init: RequestInit) => Promise<Response>;
}

/** One server's registry feed: the state folder's copy, its 24 h freshness, and one fetch in flight. */
export class AcpRegistry {
  private readonly dir: string | null;
  private readonly platform: RegistryPlatform | null;
  private readonly now: () => number;
  private readonly fetchImpl: ((url: string, init: RequestInit) => Promise<Response>) | null;
  private inFlight: Promise<CachedRegistry | null> | null = null;

  constructor(stateDir: string | null | undefined, options: AcpRegistryOptions = {}) {
    this.dir = stateDir ? path.join(stateDir, "acp-registry") : null;
    this.platform = options.platform !== undefined ? options.platform : platformKey();
    this.now = options.now ?? Date.now;
    this.fetchImpl = options.fetchImpl ?? null;
  }

  private registryFile(): string | null {
    return this.dir ? path.join(this.dir, "registry.json") : null;
  }

  private iconFile(id: string): string | null {
    return this.dir && ACP_AGENT_ID.test(id) ? path.join(this.dir, "icons", `${id}.svg`) : null;
  }

  private call(url: string, init: RequestInit): Promise<Response> {
    return (this.fetchImpl ?? fetch)(url, init);
  }

  /** The state folder's copy, with its parseable timestamp; anything unreadable counts as no copy. */
  private async cached(): Promise<(CachedRegistry & { at: number }) | null> {
    const data = await readJson(this.registryFile());
    if (!isObj(data) || typeof data.fetchedAt !== "string" || !Array.isArray(data.agents)) return null;
    const at = Date.parse(data.fetchedAt);
    if (!Number.isFinite(at)) return null;
    return { fetchedAt: data.fetchedAt, agents: data.agents, at };
  }

  /**
   * The dialog's list: the state folder's copy while it is under a day old, else one fetch (shared by
   * every concurrent caller), and the stale copy when that fails. Never throws: an unreachable CDN is
   * `offline`, which the dialog draws as the static presets alone.
   */
  async list(): Promise<AcpRegistryResponse> {
    // Nothing to keep the list or its icons in: static presets only, and no network work at all.
    if (!this.dir) return { source: "offline", agents: [] };
    const cached = await this.cached();
    if (cached && this.now() - cached.at < REGISTRY_FRESH_MS) return this.answer("cache", cached.fetchedAt, cached.agents);
    const fetched = await this.refresh();
    if (fetched) return this.answer("live", fetched.fetchedAt, fetched.agents);
    if (cached) return this.answer("cache", cached.fetchedAt, cached.agents);
    return { source: "offline", agents: [] };
  }

  private answer(source: "live" | "cache", fetchedAt: string, agents: readonly unknown[]): AcpRegistryResponse {
    return {
      source,
      fetchedAt,
      agents: agents.flatMap((raw) => {
        const agent = normalizeRegistryAgent(raw, this.platform);
        return agent ? [agent] : [];
      }),
    };
  }

  /** One fetch at a time: the dialog and an icon request asking together share the same one. */
  private refresh(): Promise<CachedRegistry | null> {
    this.inFlight ??= this.fetchAndStore().finally(() => {
      this.inFlight = null;
    });
    return this.inFlight;
  }

  private async fetchAndStore(): Promise<CachedRegistry | null> {
    const agents = await this.download();
    if (agents.length === 0) return null;
    const record: CachedRegistry = { fetchedAt: new Date(this.now()).toISOString(), agents };
    await writeJson(this.registryFile(), record);
    return record;
  }

  /** The registry file's usable entries: a malformed one is skipped, a whole-file failure is no list. */
  private async download(): Promise<RawAgent[]> {
    let res: Response;
    try {
      res = await this.call(REGISTRY_URL, {
        signal: AbortSignal.timeout(REGISTRY_TIMEOUT_MS),
        headers: { accept: "application/json" },
        redirect: "follow",
      });
    } catch {
      return [];
    }
    if (!res.ok) return [];
    const bytes = await readCapped(res, REGISTRY_MAX_BYTES);
    if (!bytes) return [];
    let parsed: unknown;
    try {
      parsed = JSON.parse(bytes.toString("utf8"));
    } catch {
      return [];
    }
    const file = registryFileSchema.safeParse(parsed);
    if (!file.success) return [];
    return file.data.agents.flatMap((entry) => {
      const agent = rawAgentSchema.safeParse(entry);
      // An entry the dialog could not draw at all (no slug, no name) is dropped here too, so the copy
      // on disk only holds rows that can become a list item.
      return agent.success && normalizeRegistryAgent(agent.data, null) ? [agent.data] : [];
    });
  }

  /**
   * One icon's bytes, or null: only an id the cached list names, only the registry's own CDN URL, only
   * an SVG the sanitiser accepts. Accepted bytes are kept beside the registry so the CDN is asked once.
   */
  async icon(id: string): Promise<Buffer | null> {
    const file = this.iconFile(id);
    if (!file) return null;
    // The list's own id first: a stored icon for an agent the registry has since dropped is not served.
    const url = await this.iconUrl(id);
    if (!url) return null;
    const stored = await fs.readFile(file).catch(() => null);
    if (stored && safeRegistryIcon(stored)) return stored;
    const bytes = await this.downloadIcon(url);
    if (!bytes) return null;
    // The bytes are served even when the copy cannot be written: the dialog gets its icon either way.
    try {
      await fs.mkdir(path.dirname(file), { recursive: true, mode: 0o700 });
      await fs.writeFile(file, bytes, { mode: 0o600 });
    } catch {
      // A read-only state folder only costs a second CDN request.
    }
    return bytes;
  }

  /** The cached entry's own icon URL, checked against the CDN host again (the file is on disk, not trusted). */
  private async iconUrl(id: string): Promise<string | null> {
    const cached = await this.cached();
    if (!cached) return null;
    const entry = cached.agents.find((agent) => isObj(agent) && agent.id === id);
    if (!entry) return null;
    const parsed = rawAgentSchema.safeParse(entry);
    return parsed.success ? registryIconUrl(parsed.data.icon) : null;
  }

  private async downloadIcon(url: string): Promise<Buffer | null> {
    let res: Response;
    try {
      // No redirect: the host check names one CDN, and a redirect could leave it.
      res = await this.call(url, { signal: AbortSignal.timeout(REGISTRY_TIMEOUT_MS), headers: { accept: "image/svg+xml" }, redirect: "error" });
    } catch {
      return null;
    }
    if (!res.ok) return null;
    const bytes = await readCapped(res, ICON_MAX_BYTES);
    return bytes && safeRegistryIcon(bytes) ? bytes : null;
  }
}

/** The headers every proxied icon is served with: an image from this origin that can load and run nothing. */
export function registryIconHeaders(): Record<string, string> {
  return {
    "Content-Type": "image/svg+xml",
    "X-Content-Type-Options": "nosniff",
    "Cache-Control": "private, max-age=86400",
    "Content-Security-Policy": ICON_CSP,
  };
}
