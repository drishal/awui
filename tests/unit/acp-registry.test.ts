// The Add dialog's ACP registry feed: one entry's normalisation per platform, the state folder's copy
// and its freshness, and every icon the server may serve. The registry file and one of its real icons
// are fixtures (a snapshot of the published 1.0.0 list), so the tests read the shapes the CDN serves.
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import request from "supertest";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  AcpRegistry,
  binaryBasename,
  ICON_MAX_BYTES,
  normalizeRegistryAgent,
  platformKey,
  REGISTRY_FRESH_MS,
  REGISTRY_ICON_PREFIX,
  REGISTRY_MAX_BYTES,
  REGISTRY_TIMEOUT_MS,
  REGISTRY_URL,
  registryIconUrl,
  safeRegistryIcon,
} from "../../src/server/acp-registry.js";
import { makeTestApp, PASS, signedIn, type TestApp, USER } from "../helpers/app.js";

const FIXTURE_DIR = path.join(import.meta.dirname, "..", "fixtures", "acp-registry");
const REGISTRY_JSON = readFileSync(path.join(FIXTURE_DIR, "registry.json"), "utf8");
const REAL_ICON = readFileSync(path.join(FIXTURE_DIR, "auggie.svg"));
const AGENT_COUNT = (JSON.parse(REGISTRY_JSON) as { agents: unknown[] }).agents.length;

const HOUR = 60 * 60 * 1000;
const NOW = Date.parse("2026-12-05T12:00:00.000Z");

/** A fresh folder per test: the registry copy and the icons live under it as they do in the state dir. */
function tempState(): string {
  return mkdtempSync(path.join(tmpdir(), "awui-acp-registry-"));
}

function registryFile(state: string): string {
  return path.join(state, "acp-registry", "registry.json");
}

function writeCache(state: string, fetchedAt: string, agents: unknown[]): void {
  mkdirSync(path.join(state, "acp-registry"), { recursive: true });
  writeFileSync(registryFile(state), JSON.stringify({ fetchedAt, agents }));
}

/** A fetch that answers one URL, and counts the calls (a test's own fake CDN). */
function fakeFetch(answer: (url: string) => Response | Promise<Response>): { calls: string[]; fetchImpl: (url: string, init: RequestInit) => Promise<Response> } {
  const calls: string[] = [];
  return {
    calls,
    fetchImpl: (url) => {
      calls.push(url);
      return Promise.resolve(answer(url));
    },
  };
}

const jsonOf = (body: string, init: ResponseInit = {}): Response => new Response(body, { status: 200, ...init });

/** The fixture registry as a cache file: what a successful fetch just wrote. */
function cachedFixture(state: string): void {
  writeCache(state, new Date(NOW).toISOString(), (JSON.parse(REGISTRY_JSON) as { agents: unknown[] }).agents);
}

function npxEntry(over: Record<string, unknown> = {}): Record<string, unknown> {
  return { id: "demo-acp", name: "Demo", version: "1.2.3", description: "A demo agent", distribution: { npx: { package: "demo-acp@1.2.3", args: ["--acp"] } }, ...over };
}

describe("one registry entry as the dialog uses it", () => {
  it("launches an npx entry as `npx -y <package> <args>`, with the entry's fixed values", () => {
    const agent = normalizeRegistryAgent(
      npxEntry({ distribution: { npx: { package: "@augmentcode/auggie@0.37.0", args: ["--acp"], env: { AUGMENT_DISABLE_AUTO_UPDATE: "1" } } } }),
      "linux-x86_64",
    );
    expect(agent?.launch).toEqual({ kind: "npx", command: "npx", args: ["-y", "@augmentcode/auggie@0.37.0", "--acp"], env: { AUGMENT_DISABLE_AUTO_UPDATE: "1" } });
  });

  it("launches a uvx entry as `uvx <package> <args>`", () => {
    const agent = normalizeRegistryAgent(
      npxEntry({ distribution: { uvx: { package: "fast-agent-acp==0.10.66", args: ["-x"], env: { FAST_AGENT_MODEL: "codexplan" } } } }),
      "linux-x86_64",
    );
    expect(agent?.launch).toEqual({ kind: "uvx", command: "uvx", args: ["fast-agent-acp==0.10.66", "-x"], env: { FAST_AGENT_MODEL: "codexplan" } });
  });

  it("names a binary by its basename only, so the user installs it, and keeps that platform's args", () => {
    const official = normalizeRegistryAgent(npxEntry({ id: "amp-acp", name: "Amp", distribution: { binary: { "linux-x86_64": { cmd: "./amp-acp", args: ["--uid="] }, "darwin-arm64": { cmd: "./amp-acp" } } } }), "linux-x86_64");
    expect(official?.launch).toEqual({ kind: "binary", command: "amp-acp", args: ["--uid="], env: {} });
    const windows = normalizeRegistryAgent(npxEntry({ id: "cursor", distribution: { binary: { "windows-x86_64": { cmd: "cursor-agent.exe" } } } }), "windows-x86_64");
    expect(windows?.launch).toEqual({ kind: "binary", command: "cursor-agent.exe", args: [], env: {} });
    expect(binaryBasename("./nested/dir/prog")).toBe("prog");
    expect(binaryBasename("./")).toBeNull();
  });

  it("makes no launch for another platform, and prefers npx, then uvx, then a binary", () => {
    const darwinOnly = { distribution: { binary: { "darwin-x86_64": { cmd: "./mac-only" } } } };
    expect(normalizeRegistryAgent(npxEntry(darwinOnly), "linux-x86_64")?.launch).toBeUndefined();
    // The entry is still listed: its row can be added by hand.
    expect(normalizeRegistryAgent(npxEntry(darwinOnly), "linux-x86_64")?.id).toBe("demo-acp");
    const all = { distribution: { binary: { "linux-x86_64": { cmd: "./bing" } }, uvx: { package: "u" }, npx: { package: "n" } } };
    expect(normalizeRegistryAgent(npxEntry(all), "linux-x86_64")?.launch?.kind).toBe("npx");
    const two = { distribution: { binary: { "linux-x86_64": { cmd: "./bing" } }, uvx: { package: "u" } } };
    expect(normalizeRegistryAgent(npxEntry(two), "linux-x86_64")?.launch?.kind).toBe("uvx");
    expect(normalizeRegistryAgent(npxEntry(two), null)?.launch?.kind).toBe("uvx");
  });

  it("strips control characters and bounds the name and the description", () => {
    const agent = normalizeRegistryAgent(npxEntry({ name: `De\u0000mo\u202e ${"n".repeat(100)}`, description: `line\u0007one\nline two ${"d".repeat(300)}` }), "linux-x86_64");
    expect(agent?.name.startsWith("De mo n")).toBe(true);
    expect(agent?.name.length).toBe(64);
    expect(agent?.description.startsWith("line one line two")).toBe(true);
    expect(agent?.description.length).toBe(200);
  });

  it("keeps an https homepage only: the website, else the repository", () => {
    expect(normalizeRegistryAgent(npxEntry({ website: "https://agoragentic.com", repository: "https://github.com/rhein1/x" }), null)?.homepage).toBe("https://agoragentic.com/");
    expect(normalizeRegistryAgent(npxEntry({ repository: "https://github.com/rhein1/x" }), null)?.homepage).toBe("https://github.com/rhein1/x");
    expect(normalizeRegistryAgent(npxEntry({ website: "http://plain.example", repository: "https://github.com/rhein1/x" }), null)?.homepage).toBe("https://github.com/rhein1/x");
    expect(normalizeRegistryAgent(npxEntry({ website: "http://plain.example", repository: "javascript:alert(1)" }), null)?.homepage).toBeUndefined();
  });

  it("offers an icon route only for the registry's own CDN, over https", () => {
    const own = normalizeRegistryAgent(npxEntry({ icon: "https://cdn.agentclientprotocol.com/registry/v1/latest/demo-acp.svg" }), null);
    expect(own?.icon).toBe(`${REGISTRY_ICON_PREFIX}demo-acp.svg`);
    expect(registryIconUrl("https://cdn.agentclientprotocol.com.evil.example/x.svg")).toBeNull();
    expect(registryIconUrl("http://cdn.agentclientprotocol.com/x.svg")).toBeNull();
    expect(registryIconUrl("https://elsewhere.example/x.svg")).toBeNull();
    expect(normalizeRegistryAgent(npxEntry({ icon: "https://elsewhere.example/x.svg" }), null)?.icon).toBeUndefined();
  });

  it("drops an entry it could not draw: no slug, no name, or a field of the wrong type", () => {
    expect(normalizeRegistryAgent(npxEntry({ id: "Not A Slug" }), null)).toBeNull();
    expect(normalizeRegistryAgent(npxEntry({ name: "   " }), null)).toBeNull();
    expect(normalizeRegistryAgent(npxEntry({ name: 42 }), null)).toBeNull();
    expect(normalizeRegistryAgent(npxEntry({ distribution: { npx: { package: 7 } } }), null)).toBeNull();
    expect(normalizeRegistryAgent("not an object", null)).toBeNull();
  });

  it("names this process's platform in the registry's own keys", () => {
    expect(platformKey("linux", "x64")).toBe("linux-x86_64");
    expect(platformKey("linux", "arm64")).toBe("linux-aarch64");
    expect(platformKey("darwin", "arm64")).toBe("darwin-aarch64");
    expect(platformKey("win32", "x64")).toBe("windows-x86_64");
    expect(platformKey("win32", "arm64")).toBeNull();
    expect(platformKey("aix", "x64")).toBeNull();
  });
});

describe("an icon the server may serve", () => {
  it("accepts a real registry icon, with or without a prolog and comments", () => {
    expect(safeRegistryIcon(REAL_ICON)).toBe(true);
    expect(safeRegistryIcon(`\uFEFF<?xml version="1.0" encoding="UTF-8"?>\n<!-- a mark -->\n<!doctype svg>\n${REAL_ICON.toString("utf8")}`)).toBe(true);
  });

  const unsafe: Array<[string, string]> = [
    ["a script element", '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>'],
    ["a foreignObject", '<svg xmlns="http://www.w3.org/2000/svg"><foreignObject><body/></foreignObject></svg>'],
    ["an event attribute", '<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"></svg>'],
    ["a javascript: URL", '<svg xmlns="http://www.w3.org/2000/svg"><a href="javascript:alert(1)"></a></svg>'],
    ["an external href", '<svg xmlns="http://www.w3.org/2000/svg"><image href="http://elsewhere/x.png"/></svg>'],
    ["an external href in single quotes", "<svg xmlns='http://www.w3.org/2000/svg'><use href='http://elsewhere/x.svg#a'/></svg>"],
    ["an iframe", '<svg xmlns="http://www.w3.org/2000/svg"><iframe src="https://elsewhere"/></svg>'],
    ["an embed", '<svg xmlns="http://www.w3.org/2000/svg"><embed src="https://elsewhere"/></svg>'],
    ["an object", '<svg xmlns="http://www.w3.org/2000/svg"><object data="https://elsewhere"/></svg>'],
    ["an @import", '<svg xmlns="http://www.w3.org/2000/svg"><style>@import url("https://elsewhere/x.css");</style></svg>'],
    ["an HTML page", "<!doctype html><html><body>hi</body></html>"],
    ["an empty body", ""],
  ];
  for (const [what, text] of unsafe) {
    it(`rejects ${what}`, () => {
      expect(safeRegistryIcon(text)).toBe(false);
    });
  }
});

describe("the state folder's copy", () => {
  it("fetches the registry once, normalises it, and keeps it on disk", async () => {
    const state = tempState();
    const { calls, fetchImpl } = fakeFetch(() => jsonOf(REGISTRY_JSON));
    const feed = new AcpRegistry(state, { fetchImpl, platform: "linux-x86_64", now: () => NOW });
    const list = await feed.list();
    expect(calls).toEqual([REGISTRY_URL]);
    expect(list.source).toBe("live");
    expect(list.fetchedAt).toBe(new Date(NOW).toISOString());
    expect(list.agents.length).toBe(AGENT_COUNT);
    expect(list.agents[0]).toMatchObject({ id: "agoragentic-acp", name: "Agoragentic", launch: { kind: "npx", command: "npx", args: ["-y", "agoragentic-mcp@1.3.0", "--acp"] } });
    const cached = JSON.parse(readFileSync(registryFile(state), "utf8")) as { fetchedAt: string; agents: unknown[] };
    expect(cached.fetchedAt).toBe(new Date(NOW).toISOString());
    expect(cached.agents.length).toBe(AGENT_COUNT);
  });

  it("serves a copy under a day old without asking the CDN again", async () => {
    const state = tempState();
    cachedFixture(state);
    const { calls, fetchImpl } = fakeFetch(() => {
      throw new Error("the CDN must not be asked for a fresh copy");
    });
    const feed = new AcpRegistry(state, { fetchImpl, platform: "linux-x86_64", now: () => NOW + HOUR });
    const list = await feed.list();
    expect(calls).toEqual([]);
    expect(list.source).toBe("cache");
    expect(list.fetchedAt).toBe(new Date(NOW).toISOString());
    expect(list.agents.length).toBe(AGENT_COUNT);
  });

  it("serves the stale copy when the fetch fails, then offline once there is none", async () => {
    const state = tempState();
    cachedFixture(state);
    const failing = fakeFetch(() => {
      throw new Error("offline");
    });
    const feed = new AcpRegistry(state, { fetchImpl: failing.fetchImpl, platform: "linux-x86_64", now: () => NOW + REGISTRY_FRESH_MS + HOUR });
    const stale = await feed.list();
    expect(failing.calls).toEqual([REGISTRY_URL]);
    expect(stale.source).toBe("cache");
    expect(stale.fetchedAt).toBe(new Date(NOW).toISOString());
    expect(stale.agents.length).toBe(AGENT_COUNT);
    // A failed fetch changes nothing on disk.
    expect((JSON.parse(readFileSync(registryFile(state), "utf8")) as { fetchedAt: string }).fetchedAt).toBe(new Date(NOW).toISOString());

    const empty = new AcpRegistry(tempState(), { fetchImpl: failing.fetchImpl, platform: "linux-x86_64", now: () => NOW });
    expect(await empty.list()).toEqual({ source: "offline", agents: [] });
  });

  it("treats a non-200, a body past 1 MiB, and a malformed file as a failed fetch", async () => {
    const tooBig = `{"agents":[${'"x"'.repeat(REGISTRY_MAX_BYTES)}]}`;
    for (const [what, body, status] of [
      ["a 500", REGISTRY_JSON, 500],
      ["a body past its cap", tooBig, 200],
      ["a file with no agents array", '{"version":"1.0.0"}', 200],
      ["a body that is not JSON", "not json", 200],
    ] as Array<[string, string, number]>) {
      const { fetchImpl } = fakeFetch(() => jsonOf(body, { status }));
      const feed = new AcpRegistry(tempState(), { fetchImpl, platform: "linux-x86_64", now: () => NOW });
      expect(await feed.list(), what).toEqual({ source: "offline", agents: [] });
    }
  });

  it("skips a malformed agent instead of failing the whole list", async () => {
    const { fetchImpl } = fakeFetch(() =>
      jsonOf(
        JSON.stringify({
          agents: [
            npxEntry(),
            { id: "Not A Slug", name: "Broken" },
            { id: "no-name", name: 42 },
            { id: "no-dist", name: "No launch", version: "0.1" },
          ],
        }),
      ),
    );
    const list = await new AcpRegistry(tempState(), { fetchImpl, platform: "linux-x86_64", now: () => NOW }).list();
    expect(list.source).toBe("live");
    expect(list.agents.map((agent) => agent.id)).toEqual(["demo-acp", "no-dist"]);
  });

  it("shares one fetch between two callers asking at once", async () => {
    let release: (() => void) | null = null;
    const calls: string[] = [];
    const tick = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 1));
    const fetchImpl = (url: string): Promise<Response> => {
      calls.push(url);
      return new Promise((resolve) => {
        release = () => resolve(jsonOf(REGISTRY_JSON));
      });
    };
    const feed = new AcpRegistry(tempState(), { fetchImpl, platform: "linux-x86_64", now: () => NOW });
    const first = feed.list();
    // Wait until the first caller's fetch is actually in flight, then let the second arrive.
    while (calls.length === 0) await tick();
    const second = feed.list();
    for (let i = 0; i < 5; i++) await tick();
    expect(calls).toEqual([REGISTRY_URL]);
    (release as (() => void) | null)?.();
    const [a, b] = await Promise.all([first, second]);
    expect(calls).toEqual([REGISTRY_URL]);
    expect(a.agents.length).toBe(b.agents.length);
  });

  it("answers offline for a server with no state folder", async () => {
    const { calls, fetchImpl } = fakeFetch(() => jsonOf(REGISTRY_JSON));
    const feed = new AcpRegistry(null, { fetchImpl, platform: "linux-x86_64", now: () => NOW });
    expect(await feed.list()).toEqual({ source: "offline", agents: [] });
    expect(calls).toEqual([]);
    expect(await feed.icon("auggie")).toBeNull();
  });

  it("asks with the 8 s timeout and its own accept header", async () => {
    let seen: RequestInit | null = null;
    const fetchImpl = (_url: string, init: RequestInit): Promise<Response> => {
      seen = init;
      return Promise.resolve(jsonOf(REGISTRY_JSON));
    };
    await new AcpRegistry(tempState(), { fetchImpl, platform: "linux-x86_64", now: () => NOW }).list();
    const init = seen as RequestInit | null;
    expect(init?.headers).toEqual({ accept: "application/json" });
    expect(init?.signal).toBeInstanceOf(AbortSignal);
    expect(REGISTRY_TIMEOUT_MS).toBe(8000);
  });
});

/** A response body from fixture bytes; the copy hands `Response` a plain ArrayBuffer-backed view. */
function svgResponse(bytes: Buffer): Response {
  return new Response(new Uint8Array(bytes));
}

describe("registry icons", () => {
  function iconFetch(icon: Response = svgResponse(REAL_ICON)): { calls: string[]; fetchImpl: (url: string) => Promise<Response> } {
    const calls: string[] = [];
    return {
      calls,
      fetchImpl: (url) => {
        calls.push(url);
        return Promise.resolve(icon);
      },
    };
  }

  it("copies a listed agent's icon from the CDN once, then serves its own copy", async () => {
    const state = tempState();
    writeCache(state, new Date(NOW).toISOString(), [npxEntry({ id: "auggie", icon: "https://cdn.agentclientprotocol.com/registry/v1/latest/auggie.svg" })]);
    const { calls, fetchImpl } = iconFetch();
    const feed = new AcpRegistry(state, { fetchImpl, platform: "linux-x86_64", now: () => NOW });
    const bytes = await feed.icon("auggie");
    expect(bytes?.equals(REAL_ICON)).toBe(true);
    expect(calls).toEqual(["https://cdn.agentclientprotocol.com/registry/v1/latest/auggie.svg"]);
    expect((await feed.icon("auggie"))?.equals(REAL_ICON)).toBe(true);
    expect(calls.length).toBe(1);
    expect(readFileSync(path.join(state, "acp-registry", "icons", "auggie.svg")).equals(REAL_ICON)).toBe(true);
  });

  it("refuses an id the copy does not list, a foreign URL, an unsafe SVG, an oversized one, and a foreign id", async () => {
    const state = tempState();
    writeCache(state, new Date(NOW).toISOString(), [
      npxEntry({ id: "auggie", icon: "https://cdn.agentclientprotocol.com/registry/v1/latest/auggie.svg" }),
      npxEntry({ id: "elsewhere", icon: "https://elsewhere.example/x.svg" }),
      npxEntry({ id: "plain", icon: "https://cdn.agentclientprotocol.com/registry/v1/latest/plain.svg" }),
    ]);
    const scripted = '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>';
    const fit = (body: string | Buffer): Response => new Response(typeof body === "string" ? body : new Uint8Array(body));
    for (const [what, id, response] of [
      ["an id the copy does not list", "missing", fit(REAL_ICON)],
      ["another host's URL", "elsewhere", fit(REAL_ICON)],
      ["a scripted SVG", "plain", fit(scripted)],
      ["an icon past its cap", "plain", fit(Buffer.concat([REAL_ICON, Buffer.alloc(ICON_MAX_BYTES)]))],
      ["a 404 from the CDN", "auggie", new Response("nope", { status: 404 })],
    ] as Array<[string, string, Response]>) {
      const { fetchImpl } = iconFetch(response);
      expect(await new AcpRegistry(state, { fetchImpl, platform: "linux-x86_64", now: () => NOW }).icon(id), what).toBeNull();
    }
    const { fetchImpl } = iconFetch();
    expect(await new AcpRegistry(state, { fetchImpl, platform: "linux-x86_64", now: () => NOW }).icon("../../etc/passwd")).toBeNull();
    expect(await new AcpRegistry(state, { fetchImpl, platform: "linux-x86_64", now: () => NOW }).icon("auggie.svg")).toBeNull();
  });
});

describe("the Settings routes", () => {
  let t: TestApp | null = null;
  afterEach(async () => {
    vi.unstubAllGlobals();
    if (t) await t.close();
    t = null;
  });

  function stubRegistry(icon: Response = svgResponse(REAL_ICON)): string[] {
    const calls: string[] = [];
    vi.stubGlobal("fetch", (url: string) => {
      calls.push(url);
      if (url === REGISTRY_URL) return Promise.resolve(new Response(REGISTRY_JSON));
      if (url.endsWith(".svg")) return Promise.resolve(icon);
      return Promise.resolve(new Response("unexpected", { status: 404 }));
    });
    return calls;
  }

  it("serves the list and its icons to this machine, and refuses a remote device both", async () => {
    const LAN = "192.168.1.50";
    t = await makeTestApp({ withSettings: true, withPassword: true, lanHosts: [LAN] });
    const calls = stubRegistry();
    const local = await signedIn(t);
    const list = await local.get("/api/settings/acp/registry").expect(200);
    expect(list.body.source).toBe("live");
    expect(list.body.agents.length).toBe(AGENT_COUNT);
    expect(calls).toEqual([REGISTRY_URL]);
    const icon = await local.get("/api/settings/acp/registry/icons/agoragentic-acp.svg").expect(200);
    expect(icon.headers["content-type"]).toBe("image/svg+xml");
    expect(icon.headers["x-content-type-options"]).toBe("nosniff");
    expect(icon.headers["cache-control"]).toBe("private, max-age=86400");
    expect(icon.headers["content-security-policy"]).toBe("default-src 'none'; style-src 'unsafe-inline'; sandbox");
    expect(Number(icon.headers["content-length"])).toBe(REAL_ICON.length);
    expect((await local.get("/api/settings/acp/registry/icons/no-such-agent.svg")).status).toBe(404);

    const host = `${LAN}:${t.port}`;
    const cookie = String((await request(t.server).post("/api/login").set("Host", host).send({ username: USER, password: PASS })).headers["set-cookie"] as unknown as string[]).split(";")[0] as string;
    calls.length = 0;
    const remoteList = await request(t.server).get("/api/settings/acp/registry").set("Host", host).set("Cookie", cookie);
    expect(remoteList.status).toBe(403);
    expect(remoteList.body.code).toBe("local_only");
    const remoteIcon = await request(t.server).get("/api/settings/acp/registry/icons/agoragentic-acp.svg").set("Host", host).set("Cookie", cookie);
    expect(remoteIcon.status).toBe(403);
    expect(remoteIcon.body.code).toBe("local_only");
    // A refused device makes this server reach nothing.
    expect(calls).toEqual([]);
  });

  it("answers offline, not an error, when the CDN cannot be reached", async () => {
    t = await makeTestApp({ withSettings: true });
    vi.stubGlobal("fetch", () => Promise.reject(new Error("offline")));
    const local = await signedIn(t);
    const list = await local.get("/api/settings/acp/registry").expect(200);
    expect(list.body).toEqual({ source: "offline", agents: [] });
    expect((await local.get("/api/settings/acp/registry/icons/auggie.svg")).status).toBe(404);
  });
});
