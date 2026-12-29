/**
 * The capture model client: config.yml's `memory.capture:` block resolved and
 * one bounded, OpenAI-compatible POST to `<base_url>/chat/completions`. It
 * never reads harness credentials, refuses redirects and URLs carrying a query,
 * and reports failures as one plain sentence without the key, URL or body.
 * model.ts holds the feature's only fetch.
 */
export const CAPTURE_TIMEOUT_MS = 60_000;
export const CAPTURE_TIMEOUT_MAX_MS = 90_000;
export const CAPTURE_RETRY_DELAY_MS = 300;
export const CAPTURE_MAX_TOKENS = 4096;
export const CAPTURE_MAX_ANSWER_BYTES = 256 * 1024;
export const CAPTURE_DEFAULT_MAX_PER_HOUR = 30;
export const CAPTURE_HOURLY_MAX = 200;
export const CAPTURE_DEFAULT_TTL_DAYS = 30;

/** The `memory.capture` block as config.yml states it. */
export interface CaptureFileConfig {
  enabled?: boolean;
  model?: string;
  base_url?: string;
  api_key_env?: string;
  api_key?: string;
  max_per_hour?: number;
  ttl_days?: number;
}

export interface MemoryCaptureConfig {
  enabled: boolean;
  model: string;
  baseUrl: string;
  /** The resolved key, or null. Never sent to a browser, never logged. */
  apiKey: string | null;
  maxPerHour: number;
  ttlDays: number;
}

const text = (value: string | undefined): string => value?.trim() ?? "";

/** The block as config.yml states it, with `api_key_env` resolved from the server's environment. */
export function captureConfigOf(file: CaptureFileConfig | undefined, env: NodeJS.ProcessEnv): MemoryCaptureConfig {
  const envKey = text(file?.api_key_env) ? text(env[text(file?.api_key_env)]) : "";
  return {
    enabled: file?.enabled === true,
    model: text(file?.model),
    baseUrl: text(file?.base_url),
    apiKey: text(file?.api_key) || envKey || null,
    maxPerHour: Math.min(Math.max(Math.trunc(file?.max_per_hour ?? CAPTURE_DEFAULT_MAX_PER_HOUR), 1), CAPTURE_HOURLY_MAX),
    ttlDays: Math.max(Math.trunc(file?.ttl_days ?? CAPTURE_DEFAULT_TTL_DAYS), 0),
  };
}

/** Loopback, link-local, private IPv4 and IPv6 hosts: plain http is allowed only to these. */
export function isPrivateHost(hostname: string): boolean {
  const host = hostname.toLowerCase().replace(/^\[|\]$/g, "");
  if (host === "localhost" || host.endsWith(".localhost")) return true;
  if (/^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(host)) return true;
  if (/^10\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(host)) return true;
  if (/^192\.168\.\d{1,3}\.\d{1,3}$/.test(host)) return true;
  if (/^172\.(?:1[6-9]|2\d|3[01])\.\d{1,3}\.\d{1,3}$/.test(host)) return true;
  if (/^169\.254\.\d{1,3}\.\d{1,3}$/.test(host)) return true;
  if (host === "::1") return true;
  if (/^f[cd][0-9a-f]{2}:/.test(host)) return true;
  if (/^fe[89ab][0-9a-f]:/.test(host)) return true;
  return false;
}

/** Why the configured endpoint is not usable, or null when it is. One sentence for the status route. */
export function baseUrlProblem(baseUrl: string): string | null {
  if (!baseUrl) return "Memory capture has no base_url: set memory.capture.base_url (an OpenAI-compatible endpoint ending in /v1).";
  let url: URL;
  try {
    url = new URL(baseUrl);
  } catch {
    return "Memory capture's base_url is not a valid URL.";
  }
  if (url.protocol !== "https:" && url.protocol !== "http:") return "Memory capture's base_url must use https (or http for a loopback or private-network host).";
  if (url.protocol === "http:" && !isPrivateHost(url.hostname)) return "Memory capture's base_url uses http to a host that is not on a loopback or private network; use https.";
  if (url.username || url.password || url.search || url.hash) return "Memory capture's base_url must not carry credentials, a query or a fragment.";
  if (!url.pathname.replace(/\/+$/, "").endsWith("/v1")) return "Memory capture's base_url must end in /v1.";
  return null;
}

/** Whether capture can run now, and if not, one sentence saying why. */
export function captureUnavailableReason(config: MemoryCaptureConfig, memoryEnabled: boolean): string | null {
  if (!memoryEnabled) return "Memory is off.";
  if (!config.enabled) return "Automatic memory capture is off.";
  if (!config.model) return "Memory capture has no model: set memory.capture.model.";
  return baseUrlProblem(config.baseUrl);
}

/** Remove a reasoning model's think block if the endpoint left it in the content (pi-book's stripThinking). */
export function stripThinking(text: string): string {
  return text.replace(/<think>[\s\S]*?<\/think>/g, "").trim();
}

export type CaptureFetch = (url: string, init: { method: string; headers: Record<string, string>; body: string; signal: AbortSignal; redirect: "manual" }) => Promise<Response>;

export interface CaptureModelRequest {
  config: MemoryCaptureConfig;
  system: string;
  prompt: string;
  /** The chat's abort signal (server dispose, or the caller's own). */
  signal?: AbortSignal;
  timeoutMs?: number;
  retryDelayMs?: number;
  fetchImpl?: CaptureFetch;
  /** What makes an address unusable, for a caller whose own rule is wider than the capture's. */
  checkAddress?: (baseUrl: string) => string | null;
  /** More fields for the body. A server that refuses them (400, 422) is asked once more with the model and the words alone. */
  extra?: Record<string, unknown>;
}

/** The model's error: one plain sentence with no key, URL query or body. */
export class CaptureModelError extends Error {
  constructor(
    message: string,
    readonly timedOut = false,
    readonly aborted = false,
  ) {
    super(message);
  }
}

function abortableDelay(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(new CaptureModelError("The capture request was cancelled.", false, true));
      return;
    }
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", onAbort);
      resolve();
    }, ms);
    const onAbort = () => {
      clearTimeout(timer);
      reject(new CaptureModelError("The capture request was cancelled.", false, true));
    };
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}

/** Read a response body without letting a huge answer sit in memory. */
async function readBounded(res: Response, maxBytes: number, signal: AbortSignal): Promise<string> {
  const body = res.body;
  if (!body) return "";
  const reader = body.getReader();
  const decoder = new TextDecoder();
  let bytes = 0;
  let out = "";
  try {
    for (;;) {
      if (signal.aborted) throw new CaptureModelError(signal.reason instanceof CaptureModelError ? signal.reason.message : "The capture request was cancelled.", false, true);
      const { done, value } = await reader.read();
      if (done) break;
      if (!value) continue;
      bytes += value.byteLength;
      if (bytes > maxBytes) {
        await reader.cancel().catch(() => undefined);
        throw new CaptureModelError("The capture model's answer was too large.", true);
      }
      out += decoder.decode(value, { stream: true });
    }
    out += decoder.decode();
    return out;
  } finally {
    reader.releaseLock();
  }
}

/** One POST to `<base>/chat/completions`, with one retry on 429 or 5xx after a short delay. */
export async function completeCapture(request: CaptureModelRequest): Promise<{ text: string; model: string }> {
  const { config } = request;
  const base = config.baseUrl.replace(/\/+$/, "");
  const problem = (request.checkAddress ?? baseUrlProblem)(config.baseUrl);
  if (problem) throw new CaptureModelError(problem);
  const fetchImpl: CaptureFetch = request.fetchImpl ?? ((url, init) => globalThis.fetch(url, init));
  const timeoutMs = Math.min(Math.max(request.timeoutMs ?? CAPTURE_TIMEOUT_MS, 1), CAPTURE_TIMEOUT_MAX_MS);
  const retryDelayMs = request.retryDelayMs ?? CAPTURE_RETRY_DELAY_MS;
  const messages = [
    { role: "system", content: request.system },
    { role: "user", content: request.prompt },
  ];
  let body = JSON.stringify({
    model: config.model || "default",
    temperature: 0,
    // A runaway generation must end: capture output is a few hundred tokens.
    max_tokens: CAPTURE_MAX_TOKENS,
    messages,
    ...request.extra,
  });
  const headers: Record<string, string> = {
    "content-type": "application/json",
    ...(config.apiKey ? { authorization: `Bearer ${config.apiKey}` } : {}),
  };

  const attempt = async (): Promise<{ text: string; status: number }> => {
    const controller = new AbortController();
    let timedOut = false;
    let aborted = false;
    const timer = setTimeout(() => {
      timedOut = true;
      controller.abort();
    }, timeoutMs);
    const onAbort = () => {
      aborted = true;
      controller.abort();
    };
    if (request.signal?.aborted) {
      aborted = true;
      controller.abort();
    } else {
      request.signal?.addEventListener("abort", onAbort, { once: true });
    }
    try {
      let res: Response;
      try {
        res = await fetchImpl(`${base}/chat/completions`, { method: "POST", headers, body, signal: controller.signal, redirect: "manual" });
      } catch (error) {
        if (timedOut) throw new CaptureModelError("The capture model did not answer in time.", true);
        if (aborted || controller.signal.aborted) throw new CaptureModelError("The capture request was cancelled.", false, true);
        if (error instanceof CaptureModelError) throw error;
        throw new CaptureModelError("The capture model could not be reached.");
      }
      if (res.status >= 300 && res.status < 400) {
        await res.body?.cancel().catch(() => undefined);
        throw new CaptureModelError("The capture model's endpoint redirected, which is refused.");
      }
      let raw: string;
      try {
        raw = await readBounded(res, CAPTURE_MAX_ANSWER_BYTES, controller.signal);
      } catch (error) {
        if (timedOut) throw new CaptureModelError("The capture model did not answer in time.", true);
        if (aborted) throw new CaptureModelError("The capture request was cancelled.", false, true);
        if (error instanceof CaptureModelError) throw error;
        throw new CaptureModelError("The capture model's answer could not be read.");
      }
      if (!res.ok) return { text: "", status: res.status };
      let parsed: unknown;
      try {
        parsed = raw ? JSON.parse(raw) : null;
      } catch {
        throw new CaptureModelError("The capture model's answer was not valid JSON.");
      }
      const content = (parsed as { choices?: Array<{ message?: { content?: unknown } }> } | null)?.choices?.[0]?.message?.content;
      const text = stripThinking(typeof content === "string" ? content : "");
      if (!text) throw new CaptureModelError("The capture model returned an empty answer.");
      return { text, status: res.status };
    } finally {
      clearTimeout(timer);
      request.signal?.removeEventListener("abort", onAbort);
    }
  };

  for (let i = 0; i < 2; i++) {
    const result = await attempt().then(
      (value) => value,
      (error: unknown) => error,
    );
    if (result instanceof Error) throw result;
    const got = result as { text: string; status: number };
    if (got.status === 429 || got.status >= 500) {
      if (i === 0) {
        await abortableDelay(retryDelayMs, request.signal);
        continue;
      }
      throw new CaptureModelError(`The capture model answered HTTP ${got.status}.`);
    }
    if (i === 0 && request.extra && (got.status === 400 || got.status === 422)) {
      // A hosted model may refuse the extra fields, a temperature or `max_tokens`; this body is the one they all take.
      body = JSON.stringify({ model: config.model || "default", messages });
      continue;
    }
    // A refused key or an unknown model is a failure to report, not an answer with nothing in it.
    if (got.status >= 400) throw new CaptureModelError(`The capture model answered HTTP ${got.status}.`);
    return { text: got.text, model: config.model || "default" };
  }
  throw new CaptureModelError("The capture model did not answer.");
}
