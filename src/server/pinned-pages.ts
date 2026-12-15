// Pages pinned into Team, independent of whichever harness produced them. The
// immutable html-render.ts files hold the documents; these records hold only
// their references, an owner's bound, and sources for the newest 20 versions.
// A new render appends rather than replaces; unpin removes that mapping, never
// the owning chat or its transcript. Guest links live in guests.ts.
import path from "node:path";
import { HTML_RENDER_MAX_HEIGHT, HTML_RENDER_MAX_TITLE, HTML_RENDER_MIN_HEIGHT, PAGE_MAX_PINS, PAGE_MAX_VERSIONS, pageOwnerSchema, type HtmlRenderRef, type PageOwner, type PinnedPage, type PinnedPageView, type PageVersionRef } from "../shared/protocol.js";
import { ChatError } from "./chats/chat.js";
import type { GuestStore } from "./guests.js";
import { isObj, readJson, writeJsonChecked } from "./state-file.js";

const ownerKey = (owner: PageOwner): string => `${owner.kind}:${owner.id}`;
const pageKey = (owner: PageOwner, renderId: string): string => `${ownerKey(owner)}:${renderId}`;
const copy = (page: PinnedPage): PinnedPage => ({ ...page, versions: page.versions.map((version) => ({ ...version })) });

const validAt = (raw: unknown): raw is number => typeof raw === "number" && Number.isInteger(raw) && raw >= 0;
const heightsOf = (raw: unknown): Array<readonly [number, number]> | undefined => Array.isArray(raw) && raw.length <= 32 && raw.every((pair) => Array.isArray(pair) && pair.length === 2 && pair.every((n) => typeof n === "number" && Number.isFinite(n) && n > 0 && n <= 100_000 && pair[1] <= HTML_RENDER_MAX_HEIGHT)) ? raw.map((pair) => [pair[0], pair[1]] as const) : undefined;
/** Refuse malformed persisted ids instead of allowing an unrelated page to be opened. */
function storedPage(raw: unknown): PinnedPage | null {
  if (!isObj(raw)) return null;
  const owner = pageOwnerSchema.safeParse(raw.owner);
  if (!owner.success || typeof raw.renderId !== "string" || !/^[0-9a-f]{32}$/.test(raw.renderId) || typeof raw.title !== "string" || raw.title.length > HTML_RENDER_MAX_TITLE) return null;
  if (!validAt(raw.createdAt) || !validAt(raw.updatedAt) || !Array.isArray(raw.versions) || raw.versions.length < 1) return null;
  const versions: PageVersionRef[] = [];
  for (const value of raw.versions.slice(-PAGE_MAX_VERSIONS)) {
    if (!isObj(value) || typeof value.id !== "string" || !/^[0-9a-f]{32}$/.test(value.id) || !validAt(value.at)) return null;
    if (typeof value.title !== "string" || value.title.length > HTML_RENDER_MAX_TITLE || typeof value.height !== "number" || !Number.isFinite(value.height) || value.height < HTML_RENDER_MIN_HEIGHT || value.height > HTML_RENDER_MAX_HEIGHT || !["chat", "routine", "room"].includes(String(value.source))) return null;
    versions.push({ id: value.id, title: value.title, height: value.height, ...(heightsOf(value.heights) ? { heights: heightsOf(value.heights) } : {}), at: value.at, source: value.source as PageVersionRef["source"] });
  }
  if (versions.length === 0) return null;
  return { owner: owner.data, renderId: raw.renderId, title: raw.title, versions, createdAt: raw.createdAt, updatedAt: raw.updatedAt };
}

export class PinnedPages {
  private readonly pages = new Map<string, PinnedPage>();
  private readonly ready: Promise<void>;
  private writes: Promise<void> = Promise.resolve();

  private constructor(private readonly file: string | null, private readonly now: () => number) {
    this.ready = this.load();
  }

  static open(stateDir: string | null, now = () => Date.now()): PinnedPages {
    return new PinnedPages(stateDir ? path.join(stateDir, "pinned-pages.json") : null, now);
  }

  private async load(): Promise<void> {
    const raw = await readJson(this.file);
    if (!isObj(raw) || !Array.isArray(raw.pages)) return;
    for (const value of raw.pages) {
      const page = storedPage(value);
      if (page) this.pages.set(pageKey(page.owner, page.renderId), page);
    }
  }

  private async run<T>(action: () => Promise<T>): Promise<T> {
    const result = this.writes.then(action);
    this.writes = result.then(() => undefined, () => undefined);
    return result;
  }

  private find(owner: PageOwner, renderId: string): PinnedPage | undefined {
    if (!/^[0-9a-f]{32}$/.test(renderId)) return undefined;
    return this.pages.get(pageKey(owner, renderId));
  }

  /** Binding errors distinguish an unknown owner from a full list, without hiding either. */
  list(owner: PageOwner, renderId?: string): PinnedPage {
    const page = renderId === undefined ? [...this.pages.values()].find((row) => row.owner.kind === owner.kind && row.owner.id === owner.id) : this.find(owner, renderId);
    if (!page) throw new ChatError(404, "page_not_pinned", "That page is not pinned here");
    return copy(page);
  }

  async view(owner: PageOwner, guests: GuestStore, renderId: string): Promise<PinnedPageView> {
    await this.ready;
    const page = this.list(owner, renderId);
    const links = await guests.listForPage(owner, renderId);
    return { ...page, guests: links.map((link) => ({ id: link.id, expiresAt: link.expiresAt, claimed: link.browserSession === "bound" })) };
  }

  async add(owner: PageOwner, page: HtmlRenderRef, source: PageVersionRef["source"], at = this.now(), earlier = false): Promise<PinnedPage | null> {
    await this.ready;
    return this.run(async () => {
      // A live bot render is always after its pin. A room's stored projection may be
      // older than the pin, so only that path needs an explicit pre-pin cutoff.
      const existing = [...this.pages.values()].find((row) => row.owner.kind === owner.kind && row.owner.id === owner.id && row.title === page.title && (earlier || at > row.createdAt));
      if (!existing) return null;
      if (existing.versions.some((version) => version.id === page.id)) return copy(existing);
      const versionAt = at;
      existing.versions.push({ id: page.id, title: page.title, height: page.height, ...(page.heights ? { heights: [...page.heights] } : {}), at: versionAt, source });
      existing.versions = existing.versions.slice(-PAGE_MAX_VERSIONS);
      existing.updatedAt = this.now();
      await this.save();
      return copy(existing);
    });
  }

  async pin(owner: PageOwner, page: HtmlRenderRef, guests: GuestStore): Promise<PinnedPageView> {
    await this.ready;
    const saved = await this.run(async () => {
      const existing = this.find(owner, page.id);
      if (existing) return existing;
      if ([...this.pages.values()].some((row) => row.owner.kind === owner.kind && row.owner.id === owner.id && row.title === page.title)) {
        throw new ChatError(409, "page_title_pinned", "A page with that title is already pinned here; use another title");
      }
      if ([...this.pages.values()].filter((row) => row.owner.kind === owner.kind && row.owner.id === owner.id).length >= PAGE_MAX_PINS) {
        throw new ChatError(409, "page_pin_limit", `Unpin an older page first. At most ${PAGE_MAX_PINS} pages belong to one ${owner.kind}.`);
      }
      const at = this.now();
      const next: PinnedPage = { owner, renderId: page.id, title: page.title, versions: [{ id: page.id, title: page.title, height: page.height, ...(page.heights ? { heights: [...page.heights] } : {}), at, source: "chat" }], createdAt: at, updatedAt: at };
      this.pages.set(pageKey(owner, next.renderId), next);
      await this.save();
      return next;
    });
    return this.view(owner, guests, saved.renderId);
  }

  async unpin(owner: PageOwner, renderId: string): Promise<boolean> {
    await this.ready;
    return this.run(async () => {
      const gone = this.pages.delete(pageKey(owner, renderId));
      if (gone) await this.save();
      return gone;
    });
  }
  /** Latest first, oldest last: each version ref is at most one bounded 512 KiB document. */
  async forOwner(owner: PageOwner, guests: GuestStore): Promise<PinnedPageView[]> {
    await this.ready;
    const rows = [...this.pages.values()].filter((row) => row.owner.kind === owner.kind && row.owner.id === owner.id).sort((a, b) => b.updatedAt - a.updatedAt).slice(0, PAGE_MAX_PINS);
    const links = await guests.listForOwner(owner);
    return rows.map((page) => ({ ...copy(page), guests: links.filter((link) => link.page.renderId === page.renderId).map((link) => ({ id: link.id, expiresAt: link.expiresAt, claimed: link.browserSession === "bound" })) }));
  }

  private save(): Promise<void> {
    return writeJsonChecked(this.file, { pages: [...this.pages.values()] });
  }
}
