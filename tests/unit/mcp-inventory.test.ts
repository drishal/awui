// The read-only MCP inventory (Settings → Connectors): each harness's own user-level file read
// as that harness spells it, the Awui harness's isolated agent folder read apart, and nothing
// but a name, a transport, and a program or a host leaving the server. The fixtures below are
// recorded shapes of pi/omp (`mcpServers`), Claude Code (`mcpServers` + `projects`), Codex
// (`[mcp_servers.*]`), OpenCode (`mcp`), and Hermes (`mcp_servers`), each with an argument, an
// env value, and a header a token could hide in: none of those may reach an entry.
import { mkdirSync, symlinkSync, unlinkSync, writeFileSync } from "node:fs";
import path from "node:path";
import request from "supertest";
import { describe, expect, it } from "vitest";
import { AWUI_ORCH_MCP_SERVER, AWUI_RENDER_MCP_SERVER, awuiMcpServerName } from "../../src/shared/awui-mcp.js";
import { mcpInventorySchema } from "../../src/shared/protocol.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { gatherMcpInventory, isAwuiOwnServer, readMcpServers } from "../../src/server/mcp-inventory.js";
import { makeTestApp, signedIn, tempDir } from "../helpers/app.js";

const PI_JSON = JSON.stringify({
  mcpServers: {
    filesystem: { command: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem", "/home/u"], env: { GITHUB_TOKEN: "ghp_secret" } },
    docs: { url: "https://mcp.example.com/mcp?token=abc", headers: { Authorization: "Bearer sk-secret" } },
    sleeper: { command: "uvi", enabled: false },
    awui: { url: "http://127.0.0.1:4783/api/orchestration/mcp" },
    "awui-orchestrate": { command: "awui", args: ["mcp"] },
  },
});

/** Every entry any shape produced: what the server may return, in full. */
const ENTRIES = (text: string, shape: Parameters<typeof readMcpServers>[0]) => readMcpServers(shape, text).servers;

describe("what a harness's own file says", () => {
  it("reads pi's mcpServers: a program, a host, and the entry's own switch", () => {
    const reading = readMcpServers("mcpServers", PI_JSON);
    expect(reading.note).toBeNull();
    expect(reading.servers.map((s) => [s.name, s.transport, s.target, s.disabled])).toEqual([
      ["filesystem", "stdio", "npx", false],
      ["docs", "http", "mcp.example.com", false],
      ["sleeper", "stdio", "uvi", true],
      ["awui", "http", "127.0.0.1:4783", false],
      ["awui-orchestrate", "stdio", "awui", false],
    ]);
  });

  it("never carries an argument, an environment value, or a header: the entry has exactly its five fields", () => {
    const text = JSON.stringify({ mcpServers: { a: { command: "npx", args: ["--token", "sk-1"], env: { KEY: "sk-2" }, headers: { Authorization: "Bearer sk-3" } } } });
    const [entry] = ENTRIES(text, "mcpServers");
    expect(Object.keys(entry ?? {}).sort()).toEqual(["awuiOwn", "disabled", "name", "target", "transport"]);
    expect(JSON.stringify(entry)).not.toContain("sk-");
  });

  it("marks awui's own servers, and only those", () => {
    const names = [...ENTRIES(PI_JSON, "mcpServers")].map((s) => [s.name, s.awuiOwn]);
    expect(names).toContainEqual(["awui", true]);
    expect(names).toContainEqual(["awui-orchestrate", true]);
    expect(names).toContainEqual(["filesystem", false]);
    expect(isAwuiOwnServer(AWUI_RENDER_MCP_SERVER)).toBe(true);
    expect(isAwuiOwnServer(AWUI_ORCH_MCP_SERVER)).toBe(true);
    expect(isAwuiOwnServer(awuiMcpServerName("render", "abc123"))).toBe(true);
    expect(isAwuiOwnServer(awuiMcpServerName("orchestrate", "abc123"))).toBe(true);
    expect(isAwuiOwnServer("awui-render")).toBe(false);
    expect(isAwuiOwnServer("github")).toBe(false);
  });

  it("reads Claude Code's file: user-level servers listed, a project's entries counted and not listed", () => {
    const text = JSON.stringify({
      mcpServers: { sentry: { type: "http", url: "https://mcp.sentry.dev/mcp" } },
      projects: { "/home/u/app": { mcpServers: { local: { command: "uvx", args: ["tools"] } } }, "/home/u/other": { mcpServers: {} } },
    });
    const reading = readMcpServers("claude", text);
    expect(reading.servers).toEqual([{ name: "sentry", transport: "http", target: "mcp.sentry.dev", disabled: false, awuiOwn: false }]);
    expect(reading.note).toBe("1 project-scoped entry is not listed here.");
  });

  it("reads OpenCode's mcp map: a local command array and a remote URL", () => {
    const text = JSON.stringify({
      mcp: {
        tools: { type: "local", command: ["uvx", "tools-mcp"], environment: { TOOLS_KEY: "sk-secret" }, enabled: true },
        notion: { type: "remote", url: "https://mcp.notion.com/mcp", headers: { Authorization: "Bearer sk-secret" } },
        gone: { type: "local", command: ["npx", "x"], enabled: false },
      },
    });
    expect(ENTRIES(text, "opencode").map((s) => [s.name, s.transport, s.target, s.disabled])).toEqual([
      ["tools", "stdio", "uvx", false],
      ["notion", "http", "mcp.notion.com", false],
      ["gone", "stdio", "npx", true],
    ]);
  });

  it("reads Hermes's mcp_servers map", () => {
    const text = ["mcp_servers:", "  time:", "    command: uvx", '    args: ["mcp-server-time"]', "  feeds:", "    url: https://feeds.example.com/mcp", "    headers:", '      X-Key: "sk-secret"', ""].join("\n");
    expect(ENTRIES(text, "hermes").map((s) => [s.name, s.transport, s.target])).toEqual([
      ["time", "stdio", "uvx"],
      ["feeds", "http", "feeds.example.com"],
    ]);
  });

  it("reads Codex's config.toml for mcp_servers tables, and ignores every other table", () => {
    const text = [
      'model = "gpt-5"',
      "[tui]",
      "screen_reader_detection_done = true",
      "",
      "[mcp_servers.filesystem]",
      'command = "npx"',
      'args = ["-y", "@modelcontextprotocol/server-filesystem"]',
      "env = { GITHUB_TOKEN = \"ghp_secret\" }",
      "",
      "[mcp_servers.filesystem.env]",
      'EXTRA = "sk-secret"',
      "",
      "[mcp_servers.docs]",
      'url = "https://mcp.example.com/mcp"',
      "bearer_token_env_var = \"DOCS_TOKEN\"",
      "",
      "[mcp_servers.old]",
      'command = "avi"',
      "enabled = false",
    ].join("\n");
    expect(ENTRIES(text, "codex").map((s) => [s.name, s.transport, s.target, s.disabled])).toEqual([
      ["filesystem", "stdio", "npx", false],
      ["docs", "http", "mcp.example.com", false],
      ["old", "stdio", "avi", true],
    ]);
  });

  it("says a broken file does not parse in awui's words, never the parser's (which can quote a value)", () => {
    const reading = readMcpServers("mcpServers", '{"mcpServers": {"x": {"env": {"TOKEN": "sk-secret"}}');
    expect(reading.servers).toEqual([]);
    expect(reading.note).toBe("Its JSON does not parse, so nothing was read.");
    const yaml = readMcpServers("hermes", "mcp_servers:\n  a:\n   - [unclosed");
    expect(yaml.note).toBe("Its YAML does not parse, so nothing was read.");
  });

  it("reads an empty file as a file with no servers", () => {
    expect(readMcpServers("mcpServers", "\n")).toEqual({ servers: [], note: null });
    expect(readMcpServers("codex", "# nothing yet\n")).toEqual({ servers: [], note: null });
  });

  it("caps the list and says so", () => {
    const many = Object.fromEntries(Array.from({ length: 45 }, (_, i) => [`s${i}`, { command: "cmd" }]));
    const reading = readMcpServers("mcpServers", JSON.stringify({ mcpServers: many }));
    expect(reading.servers).toHaveLength(40);
    expect(reading.note).toBe("Only the first 40 servers are listed.");
  });
});

/** A home folder with one harness's file somewhere under it. */
function homeWith(files: Record<string, string>): string {
  const home = tempDir("awui-mcp-home-");
  for (const [relative, text] of Object.entries(files)) {
    mkdirSync(path.dirname(path.join(home, relative)), { recursive: true });
    writeFileSync(path.join(home, relative), text);
  }
  return home;
}

const HARNESSES = [
  { id: "pi", displayName: "Pi", installed: true },
  { id: "hermes", displayName: "Hermes", installed: true },
  { id: "grok", displayName: "Grok Build", installed: true },
  { id: "awui", displayName: "Awui", installed: true },
];

describe("the inventory", () => {
  it("groups one harness's file, and reads the Awui harness apart from the coding ones", async () => {
    const home = homeWith({
      ".pi/agent/mcp.json": PI_JSON,
      ".hermes/config.yaml": "mcp_servers:\n  time:\n    command: uvx\n",
      "state/awui-agent/mcp.json": JSON.stringify({ mcpServers: { "awui-r-abcd12": { command: "node" } } }),
    });
    const inventory = await gatherMcpInventory({ home, stateDir: path.join(home, "state"), harnesses: HARNESSES });
    expect(inventory.groups.map((g) => g.harnessId)).toEqual(["pi", "hermes", "grok"]);
    const pi = inventory.groups.find((g) => g.harnessId === "pi")!;
    expect(pi).toMatchObject({ installed: true, source: "~/.pi/agent/mcp.json", note: null });
    expect(pi.servers).toHaveLength(5);
    expect(inventory.groups.find((g) => g.harnessId === "grok")).toMatchObject({ source: null, servers: [] });
    // The Awui harness is not a coding group; its own list is the one a bot's chat reaches, read from its agent folder.
    expect(inventory.awui).toMatchObject({ harnessId: "awui", installed: true, source: "Awui agent folder" });
    expect(inventory.awui.servers.map((s) => [s.name, s.awuiOwn])).toEqual([["awui-r-abcd12", true]]);
    expect(mcpInventorySchema.parse(inventory)).toEqual(inventory);
  });

  it("says why a harness has nothing to show, rather than leaving a row blank", async () => {
    const home = homeWith({});
    const inventory = await gatherMcpInventory({ home, stateDir: null, harnesses: HARNESSES });
    const pi = inventory.groups.find((g) => g.harnessId === "pi")!;
    expect(pi).toMatchObject({ servers: [], note: "No such file, so it has no MCP servers of its own.", source: "~/.pi/agent/mcp.json" });
    expect(inventory.awui).toMatchObject({ installed: false, source: null, servers: [] });
    expect(inventory.awui.note).toContain("no state folder");
  });

  it("does not read an uninstalled harness's file", async () => {
    const home = homeWith({ ".pi/agent/mcp.json": PI_JSON });
    const inventory = await gatherMcpInventory({ home, stateDir: null, harnesses: [{ id: "pi", displayName: "Pi", installed: false }] });
    expect(inventory.groups[0]).toMatchObject({ installed: false, servers: [], note: "Not installed here." });
  });

  it("refuses a link that leaves the home folder instead of following it", async () => {
    const outside = path.join(tempDir("awui-mcp-outside-"), "mcp.json");
    writeFileSync(outside, PI_JSON);
    const home = tempDir("awui-mcp-home-");
    mkdirSync(path.join(home, ".pi", "agent"), { recursive: true });
    symlinkSync(outside, path.join(home, ".pi", "agent", "mcp.json"));
    const inventory = await gatherMcpInventory({ home, stateDir: null, harnesses: [HARNESSES[0]!] });
    expect(inventory.groups[0]).toMatchObject({ servers: [], note: "It is a link outside the folder awui reads, so it was not followed." });
    // A link inside the home folder is followed: sharing a config between two folders is the user's own setup.
    const inside = path.join(home, "shared-mcp.json");
    writeFileSync(inside, PI_JSON);
    unlinkSync(path.join(home, ".pi", "agent", "mcp.json"));
    symlinkSync(inside, path.join(home, ".pi", "agent", "mcp.json"));
    const followed = await gatherMcpInventory({ home, stateDir: null, harnesses: [HARNESSES[0]!] });
    expect(followed.groups[0]?.servers).toHaveLength(5);
  });

  it("clips a long display name to 80 characters with an ellipsis, and never leaks a state folder outside the home", async () => {
    const home = homeWith({});
    const state = tempDir("awui-mcp-state-outside-");
    mkdirSync(path.join(state, "awui-agent"), { recursive: true });
    writeFileSync(path.join(state, "awui-agent/mcp.json"), JSON.stringify({ mcpServers: { "awui-r-abcd12": { command: "node" } } }));
    const longName = "A very long harness display name that goes on and on ".repeat(3);
    const inventory = await gatherMcpInventory({
      home,
      stateDir: state,
      harnesses: [{ id: "pi", displayName: longName, installed: true }, { id: "awui", displayName: "Awui", installed: true }],
    });
    const pi = inventory.groups[0]!;
    expect(pi.displayName.length).toBe(80);
    expect(pi.displayName.endsWith("…")).toBe(true);
    expect(inventory.awui.source).toBe("Awui agent folder");
    expect(inventory.awui.source).not.toContain(state);
    expect(inventory.awui.servers).toHaveLength(1);
  });

  it("clips by wire code units, never splits a surrogate pair or changes a discovery id", async () => {
    const home = homeWith({});
    const shared = "x".repeat(65);
    const omitted = await gatherMcpInventory({
      home, stateDir: home,
      harnesses: [
        { id: `${shared}-a`, displayName: "One", installed: true },
        { id: `${shared}-b`, displayName: "Two", installed: true },
      ],
    });
    expect(omitted.groups).toEqual([]);
    expect(mcpInventorySchema.parse(omitted).awui.source).toBe("Awui agent folder");
    const inventory = await gatherMcpInventory({ home, stateDir: home, harnesses: [{ id: "pi", displayName: "😀".repeat(41), installed: true }] });
    expect(inventory.groups[0]!.harnessId).toBe("pi");
    expect(inventory.groups[0]!.displayName).toBe("😀".repeat(39) + "…");
    // The ellipsis reserves one code unit, so retaining its unused pair would split no glyph.
    expect(inventory.groups[0]!.displayName.length).toBe(79);
    expect(mcpInventorySchema.parse(inventory).groups[0]!.servers).toEqual([]);
  });

  it("refuses a file past its cap, and a folder where the file should be", async () => {
    const home = homeWith({ ".pi/agent/mcp.json": `{"mcpServers": {"a": {"command": "${"x".repeat(300 * 1024)}"}}}` });
    const big = await gatherMcpInventory({ home, stateDir: null, harnesses: [HARNESSES[0]!] });
    expect(big.groups[0]).toMatchObject({ servers: [], note: "It is larger than 256 KB, so it was not read." });
    const folderHome = tempDir("awui-mcp-home-");
    mkdirSync(path.join(folderHome, ".claude.json"), { recursive: true });
    const folder = await gatherMcpInventory({ home: folderHome, stateDir: null, harnesses: [{ id: "claude", displayName: "Claude Code", installed: true }] });
    expect(folder.groups[0]).toMatchObject({ servers: [], note: "It is not a regular file." });
  });
});

describe("GET /api/mcp/inventory", () => {
  it("answers behind the session with the harnesses this server runs, and the Awui harness apart", async () => {
    const t = await makeTestApp({ extraHarnesses: [new FakeAdapter({ id: "pi", displayName: "Pi" })] });
    try {
      mkdirSync(path.join(t.root, ".pi", "agent"), { recursive: true });
      writeFileSync(path.join(t.root, ".pi", "agent", "mcp.json"), PI_JSON);
      const res = await (await signedIn(t)).get("/api/mcp/inventory").expect(200);
      expect(res.body.groups.map((g: { harnessId: string }) => g.harnessId)).toEqual(["pi", "fake", "fake-b"]);
      // No token, argument, or header, anywhere in the answer.
      expect(JSON.stringify(res.body)).not.toContain("ghp_secret");
      expect(JSON.stringify(res.body)).not.toContain("sk-");
      expect(res.body.groups[0].servers).toContainEqual({ name: "docs", transport: "http", target: "mcp.example.com", disabled: false, awuiOwn: false });
      expect(res.body.awui).toMatchObject({ harnessId: "awui", installed: false });
    } finally {
      await t.close();
    }
  });

  it("is refused to a device on the network that has not signed in", async () => {
    const t = await makeTestApp({ withPassword: true, lanHosts: ["192.168.1.50"] });
    try {
      await request(t.server).get("/api/mcp/inventory").set("Host", `192.168.1.50:${t.port}`).expect(401);
    } finally {
      await t.close();
    }
  });
});
