// The Compare chart's scores (config.yml's `model_scores`, off by default): Stencil's public model catalogue, fetched only
// while the setting is on and somebody opens Compare, at most once a day. Nothing about the person or their chats is sent;
// it is one plain download. What the chart needs of it (a name, a score and a price for some sixty models) is kept in the
// state folder, so an old copy still draws when the catalogue cannot be reached.
import path from "node:path";
import { promisify } from "node:util";
import { zstdDecompress } from "node:zlib";
import type { ModelScore, ModelScoresResponse } from "../shared/protocol.js";
import { catalogueScores } from "../shared/model-frontier.js";
import { readCapped } from "./acp-registry.js";
import { isObj, readJson, writeJson } from "./state-file.js";
import { readUserConfig } from "./user-config.js";

export const MODEL_SCORES_URL = "https://catalog.stencil.so/models.json.zstd";
export const MODEL_SCORES_FRESH_MS = 24 * 60 * 60 * 1000;
/** A catalogue that could not be read is not asked again for this long. */
export const MODEL_SCORES_RETRY_MS = 10 * 60 * 1000;
const TIMEOUT_MS = 20_000;
/** It is about 260 KB packed and 4 MB unpacked now. */
const MAX_PACKED = 4 * 1024 * 1024;
const MAX_BYTES = 32 * 1024 * 1024;

/** Whether the setting is on, read per request so a change in Settings counts at once. A file that does not parse is off. */
export function modelScoresEnabled(configDir: string | null): boolean {
  try {
    return readUserConfig(configDir)?.config.model_scores === true;
  } catch {
    return false;
  }
}

export interface ModelScoresOptions {
  now?: () => number;
  /** The network call (tests). */
  fetchImpl?: (url: string, init: RequestInit) => Promise<Response>;
}

export class ModelScores {
  private readonly file: string | null;
  private readonly now: () => number;
  private readonly fetchImpl: ((url: string, init: RequestInit) => Promise<Response>) | null;
  private inFlight: Promise<ModelScore[] | null> | null = null;
  private triedAt = 0;

  constructor(stateDir: string | null | undefined, options: ModelScoresOptions = {}) {
    this.file = stateDir ? path.join(stateDir, "model-scores.json") : null;
    this.now = options.now ?? Date.now;
    this.fetchImpl = options.fetchImpl ?? null;
  }

  /** The scores at once from the kept copy, however old, with a new one read behind it; the first ask waits for the download. */
  async list(): Promise<ModelScoresResponse> {
    const kept = await readJson(this.file);
    const models = isObj(kept) && typeof kept.fetchedAt === "number" && Array.isArray(kept.models) ? (kept.models as ModelScore[]) : null;
    if (models && this.now() - (kept as { fetchedAt: number }).fetchedAt < MODEL_SCORES_FRESH_MS) return { enabled: true, models };
    const fetched = this.refresh();
    return { enabled: true, models: models ?? (await fetched) ?? [] };
  }

  private refresh(): Promise<ModelScore[] | null> {
    if (this.inFlight) return this.inFlight;
    if (!this.file || this.now() - this.triedAt < MODEL_SCORES_RETRY_MS) return Promise.resolve(null);
    this.triedAt = this.now();
    this.inFlight = this.download()
      .catch(() => null)
      .finally(() => {
        this.inFlight = null;
      });
    return this.inFlight;
  }

  private async download(): Promise<ModelScore[] | null> {
    const res = await (this.fetchImpl ?? fetch)(MODEL_SCORES_URL, { signal: AbortSignal.timeout(TIMEOUT_MS), redirect: "follow" });
    const packed = res.ok ? await readCapped(res, MAX_PACKED) : null;
    if (!packed) return null;
    const text = (await promisify(zstdDecompress)(packed, { maxOutputLength: MAX_BYTES })).toString("utf8");
    const models = catalogueScores(JSON.parse(text));
    if (models.length === 0) return null;
    await writeJson(this.file, { fetchedAt: this.now(), models });
    return models;
  }
}
