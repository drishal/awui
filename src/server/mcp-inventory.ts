// Which MCP servers each harness is configured with, and which of them a bot's own chat can
// reach. Read-only, and deliberately shallow: awui opens the user-level config file each
// harness already reads, takes a server's name, its transport, and the program or the
// endpoint's host out of it, and stops there. Arguments, `env` values, and `headers` are
// never copied into the answer — an env value is where a token lives — and no server is
// ever started to ask it anything.
//
// The Awui harness is read apart from the rest, from its own isolated agent folder
// (harness/awui.ts), because a bot's own chat reaches connectors only from there. Its
// render_html and delegation tools arrive as harness extensions, not as MCP servers, so a
// config entry named awui is marked as awui's own rather than as a connector of the user's.
//
// Bounds and refusals: one file per harness, 256 KB at most, at most 40 servers listed; a
// path that resolves outside the home folder (or the state folder, for the Awui harness) is
// refused rather than followed, and a file that does not parse is reported in awui's words,
// never a parser's (a YAML error quotes the line it failed on, which could be a value).
import { promises as fs } from "node:fs";
import path from "node:path";
import { parse as parseYaml } from "yaml";
import { AWUI_MCP_SERVER_PREFIX, AWUI_ORCH_MCP_SERVER, AWUI_RENDER_MCP_SERVER } from "../shared/awui-mcp.js";
import { MAX_MCP_GROUPS, MAX_MCP_SERVERS, type McpInventory, type McpInventoryGroup, type McpServerEntry, type McpTransport } from "../shared/protocol.js";
import { AWUI_AGENT_DIR } from "./awui-paths.js";

/** One config file's cap: an MCP file is a handful of entries, and a huge one is not read. */
const MAX_CONFIG_BYTES = 256 * 1024;

/** Longest program or host a row carries. */
const MAX_TARGET = 200;
/** Longest harness id one group carries: an id is this server's own discovery key, never a title. */
const MAX_HARNESS_ID = 64;
/** Longest display name one group carries: the dialog shows one line. */
const MAX_DISPLAY_NAME = 80;
/** One chat's server pair on OpenCode (shared/awui-mcp.ts), as a config written by hand would spell it. */
const PER_CHAT_SERVER = new RegExp(`^${AWUI_MCP_SERVER_PREFIX}[ro]-[a-z0-9]+$`);

/** How one harness's own file spells its servers; each shape is recorded in tests/unit/mcp-inventory.test.ts. */
export type McpConfigShape = "mcpServers" | "claude" | "opencode" | "hermes" | "codex";

/** What one file said: its servers, and why the list is empty or short when it is. */
export interface McpFileReading {
  servers: McpServerEntry[];
  note: string | null;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** A name or a program cut to one row: a config may hold anything, and the dialog shows one line. */
function clip(text: string, max: number): string {
  // The wire limit is UTF-16 units as `.length` counts them; cutting a surrogate pair creates invalid later decoding.
  if (text.length <= max) return text;
  let prefix = "";
  let units = 0;
  for (const char of text) {
    if (units + char.length > max - 1) break;
    units += char.length;
    prefix += char;
  }
  return `${prefix}…`;
}

/**
 * awui's own tool servers as a harness config names them: the render server, the orchestration
 * server, or one chat's pair on OpenCode (`awui-r-<id>`, `awui-o-<id>`, shared/awui-mcp.ts).
 */
export function isAwuiOwnServer(name: string): boolean {
  return name === AWUI_RENDER_MCP_SERVER || name === AWUI_ORCH_MCP_SERVER || PER_CHAT_SERVER.test(name);
}

/** The program a stdio entry runs, as written: one executable, so no argument rides along. */
function stdioTarget(command: unknown): string {
  const first = Array.isArray(command) ? command[0] : command;
  return typeof first === "string" ? clip(first.trim(), MAX_TARGET) : "";
}

/** An endpoint's host, never its path, query, or a userinfo a URL can carry a credential in. */
function httpTarget(url: unknown): string {
  if (typeof url !== "string" || url.trim() === "") return "";
  try {
    return clip(new URL(url.trim()).host, MAX_TARGET);
  } catch {
    return "";
  }
}

/** One entry, from the couple of fields every shape shares. */
function serverEntry(name: string, fields: { command?: unknown; url?: unknown; disabled?: unknown }): McpServerEntry {
  const transport: McpTransport = fields.url !== undefined && fields.url !== "" ? "http" : fields.command !== undefined ? "stdio" : "unknown";
  return {
    name: clip(name.trim(), 120),
    transport,
    target: transport === "http" ? httpTarget(fields.url) : transport === "stdio" ? stdioTarget(fields.command) : "",
    disabled: fields.disabled === true,
    awuiOwn: isAwuiOwnServer(name),
  };
}

/** An entry whose own switch is off: `enabled: false` (pi, OpenCode, Codex) or `disabled: true`. */
function switchedOff(value: Record<string, unknown>): boolean {
  return value.enabled === false || value.disabled === true;
}

/** The list cut at the cap, with the reason said once when it was. */
function bounded(servers: McpServerEntry[]): McpFileReading {
  if (servers.length <= MAX_MCP_SERVERS) return { servers, note: null };
  return { servers: servers.slice(0, MAX_MCP_SERVERS), note: `Only the first ${MAX_MCP_SERVERS} servers are listed.` };
}

/** The `mcpServers` shape pi, omp, and Claude Code write: each entry a command or a URL. */
function readMcpServersObject(servers: unknown): McpFileReading {
  if (servers === undefined) return { servers: [], note: null };
  if (!isRecord(servers)) return { servers: [], note: "Its mcpServers is not an object of servers." };
  const entries = Object.entries(servers).map(([name, value]) => {
    if (!isRecord(value)) return serverEntry(name, {});
    return serverEntry(name, { command: value.command, url: value.url, disabled: switchedOff(value) });
  });
  return bounded(entries);
}

/** OpenCode's `mcp` map: `local` runs a command array, `remote` has a URL. */
function readOpenCode(mcp: unknown): McpFileReading {
  if (mcp === undefined) return { servers: [], note: null };
  if (!isRecord(mcp)) return { servers: [], note: "Its mcp is not an object of servers." };
  const entries = Object.entries(mcp).map(([name, value]) => {
    if (!isRecord(value)) return serverEntry(name, {});
    const remote = value.type === "remote" || value.url !== undefined;
    return serverEntry(name, { command: remote ? undefined : value.command, url: remote ? value.url : undefined, disabled: switchedOff(value) });
  });
  return bounded(entries);
}

/** Hermes's `mcp_servers` map (or a list of named entries, which its docs also allow). */
function readHermes(servers: unknown): McpFileReading {
  if (servers === undefined) return { servers: [], note: null };
  const pairs: [string, unknown][] = Array.isArray(servers)
    ? servers.flatMap((value, i) => (isRecord(value) ? [[typeof value.name === "string" && value.name.trim() !== "" ? value.name : `server ${i + 1}`, value] as [string, unknown]] : []))
    : isRecord(servers)
      ? Object.entries(servers)
      : [];
  if (!Array.isArray(servers) && !isRecord(servers)) return { servers: [], note: "Its mcp_servers is not an object of servers." };
  return bounded(
    pairs.map(([name, value]) =>
      isRecord(value) ? serverEntry(name, { command: value.command, url: value.url, disabled: switchedOff(value) }) : serverEntry(name, {}),
    ),
  );
}

/**
 * Codex's config.toml, read for `[mcp_servers.<name>]` tables only: `command`, `url`, and
 * `enabled`. No TOML parser ships with awui, and adding one for three keys is not worth a
 * dependency; this reads the recorded shape (tests/unit/mcp-inventory.test.ts) and ignores
 * every other table, so an unreadable corner costs an entry, never a wrong one.
 */
export function readCodexToml(text: string): McpFileReading {
  const entries: McpServerEntry[] = [];
  /** The table a line is in, when it is one of the servers' own. */
  let current: { name: string; fields: { command?: unknown; url?: unknown; disabled?: unknown } } | null = null;
  const flush = () => {
    if (current !== null) entries.push(serverEntry(current.name, current.fields));
    current = null;
  };
  for (const raw of text.split("\n")) {
    const line = raw.trim();
    if (line === "" || line.startsWith("#")) continue;
    const header = /^\[\[?([^\]]+)\]\]?$/.exec(line);
    if (header) {
      const parts = (header[1] ?? "").split(".").map((part) => part.trim().replace(/^["']|["']$/g, ""));
      // `[mcp_servers.name]` opens the entry; `[mcp_servers.name.env]` is a table inside the same
      // server, so the entry keeps the fields it already had rather than starting a second one.
      const name = parts[0] === "mcp_servers" ? (parts[1] ?? "") : "";
      if (name === "") {
        flush();
        continue;
      }
      if (current === null || current.name !== name) {
        flush();
        current = { name, fields: {} };
      }
      continue;
    }
    if (current === null) continue;
    const pair = /^([A-Za-z0-9_-]+)\s*=\s*(.+)$/.exec(line);
    if (!pair) continue;
    const key = pair[1] ?? "";
    const value = (pair[2] ?? "").replace(/\s+#.*$/, "").trim();
    const unquoted = /^(['"])(.*)\1$/.exec(value)?.[2] ?? null;
    if (key === "command" && unquoted !== null) current.fields.command = unquoted;
    else if (key === "url" && unquoted !== null) current.fields.url = unquoted;
    else if (key === "enabled" && (value === "false" || value === "true")) current.fields.disabled = value === "false";
  }
  flush();
  return bounded(entries);
}

/** One harness's file as text, read as its shape says. Pure: the text is the caller's. */
export function readMcpServers(shape: McpConfigShape, text: string): McpFileReading {
  // An empty file is a file with nothing in it, not one that failed to parse.
  if (text.trim() === "") return { servers: [], note: null };
  if (shape === "codex") return readCodexToml(text);
  let parsed: unknown;
  try {
    parsed = shape === "hermes" ? parseYaml(text) : JSON.parse(text);
  } catch {
    // The parser's own words are not repeated: a YAML or JSON error can quote the line it failed on.
    return { servers: [], note: `Its ${shape === "hermes" ? "YAML" : "JSON"} does not parse, so nothing was read.` };
  }
  if (!isRecord(parsed)) return { servers: [], note: "It is not an object of settings." };
  if (shape === "opencode") return readOpenCode(parsed.mcp);
  if (shape === "hermes") return readHermes(parsed.mcp_servers);
  const reading = readMcpServersObject(parsed.mcpServers);
  if (shape !== "claude" || reading.note !== null) return reading;
  // Claude Code keeps `claude mcp add -s local` entries per project inside this same file. This
  // panel is machine-wide, so they are counted, not listed: their file is another project's.
  const projectCount = isRecord(parsed.projects)
    ? Object.values(parsed.projects).reduce<number>((sum, project) => sum + (isRecord(project) && isRecord(project.mcpServers) ? Object.keys(project.mcpServers).length : 0), 0)
    : 0;
  return { servers: reading.servers, note: projectCount === 0 ? null : `${projectCount} project-scoped ${projectCount === 1 ? "entry is" : "entries are"} not listed here.` };
}

/** Whether `child` is `root` or sits under it, after both were resolved. */
function inside(child: string, root: string): boolean {
  const rel = path.relative(root, child);
  return rel === "" || (!rel.startsWith("..") && !path.isAbsolute(rel));
}

/** A file's text or the reason it was not read; `text: null, problem: null` is "no such file". */
export interface ConfigFileRead {
  text: string | null;
  problem: string | null;
}

/**
 * One config file, read only when it really is a file under `root`: a symlink is resolved first
 * and a target outside `root` is refused (a link in a home folder must not carry a read to
 * another user's file), and a file past the cap or holding a NUL byte is refused too.
 */
export async function readConfigFile(abs: string, root: string): Promise<ConfigFileRead> {
  try {
    const stat = await fs.lstat(abs).catch((error: NodeJS.ErrnoException) => {
      if (error.code === "ENOENT" || error.code === "ENOTDIR") return null;
      throw error;
    });
    if (stat === null) return { text: null, problem: null };
    // The link is followed only to compare its target with the folders awui reads; the bytes come from the resolved path.
    const real = await fs.realpath(abs);
    if (!inside(real, await fs.realpath(root))) return { text: null, problem: "It is a link outside the folder awui reads, so it was not followed." };
    const target = await fs.stat(real);
    if (!target.isFile()) return { text: null, problem: "It is not a regular file." };
    if (target.size > MAX_CONFIG_BYTES) return { text: null, problem: "It is larger than 256 KB, so it was not read." };
    const text = await fs.readFile(real, "utf8");
    if (text.slice(0, 8192).includes("\0")) return { text: null, problem: "It is not a text file." };
    return { text, problem: null };
  } catch {
    // Permissions, a broken link, a folder in place of the file: one reason, and never the OS's own words (they can name a path).
    return { text: null, problem: "It could not be read." };
  }
}

/** One harness's user-level file: where it is, how it spells its servers, and how a person writes that path. */
interface HarnessFile {
  file: string;
  shape: McpConfigShape;
  label: string;
}

/**
 * The file each harness reads its user-level servers from. A harness with no line here is
 * reported as one awui cannot read, rather than guessed at: grok keeps its servers in its
 * own session store, DSH takes them per session, and an ACP agent does what its own app says.
 */
const HARNESS_FILES: Record<string, HarnessFile> = {
  pi: { file: path.join(".pi", "agent", "mcp.json"), shape: "mcpServers", label: "~/.pi/agent/mcp.json" },
  omp: { file: path.join(".omp", "agent", "mcp.json"), shape: "mcpServers", label: "~/.omp/agent/mcp.json" },
  claude: { file: ".claude.json", shape: "claude", label: "~/.claude.json" },
  codex: { file: path.join(".codex", "config.toml"), shape: "codex", label: "~/.codex/config.toml" },
  opencode: { file: path.join(".config", "opencode", "opencode.json"), shape: "opencode", label: "~/.config/opencode/opencode.json" },
  hermes: { file: path.join(".hermes", "config.yaml"), shape: "hermes", label: "~/.hermes/config.yaml" },
};


/** A stable source label, not the server's state-folder path; the config itself stays state-confined. */
const AWUI_SOURCE = "Awui agent folder";

/** A group's display name is clipped; its discovery key is not altered into a collision. */
function groupOf(harness: McpHarnessInput): Pick<McpInventoryGroup, "harnessId" | "displayName"> {
  return { harnessId: harness.id.trim(), displayName: clip(harness.displayName.trim(), MAX_DISPLAY_NAME) };
}

export interface McpHarnessInput {
  id: string;
  displayName: string;
  /** Discovery's verdict: an uninstalled harness's file is not read. */
  installed: boolean;
}

export interface McpInventoryInput {
  home: string;
  /** The server's state folder, where the Awui harness's agent folder lives; null when it has none. */
  stateDir: string | null;
  /** The harnesses this server runs, in the order its menu lists them. */
  harnesses: McpHarnessInput[];
}

/** One harness's group, read from its own file. Never throws for a missing or unreadable file. */
async function readHarnessGroup(input: McpInventoryInput, harness: McpHarnessInput): Promise<McpInventoryGroup> {
  const identity = groupOf(harness);
  const read = HARNESS_FILES[harness.id];
  if (read === undefined) {
    return {
      ...identity,
      installed: harness.installed,
      source: null,
      note: "awui does not read this harness's MCP setup: it keeps its servers in its own store or takes them per session.",
      servers: [],
    };
  }
  if (!harness.installed) return { ...identity, installed: false, source: read.label, note: "Not installed here.", servers: [] };
  const file = await readConfigFile(path.join(input.home, read.file), input.home);
  const base = { ...identity, installed: true, source: read.label };
  if (file.problem !== null) return { ...base, note: file.problem, servers: [] };
  if (file.text === null) return { ...base, note: "No such file, so it has no MCP servers of its own.", servers: [] };
  const reading = readMcpServers(read.shape, file.text);
  return { ...base, note: reading.note, servers: reading.servers };
}

/**
 * The Awui harness's own list, read from its isolated agent folder. Missing when this server
 * runs without an Awui harness, and empty when the folder holds no mcp.json — which is the
 * usual case: the user's Pi setup is not copied in, and a bot reaches connectors only from here.
 */
async function readAwuiGroup(input: McpInventoryInput, enabled: boolean): Promise<McpInventoryGroup> {
  const base = { ...groupOf({ id: "awui", displayName: "Awui", installed: enabled }), installed: enabled, servers: [] as McpServerEntry[] };
  if (input.stateDir === null) return { ...base, installed: false, source: null, note: "This server keeps no state folder, so the Awui harness has no agent folder." };
  const file = path.join(input.stateDir, AWUI_AGENT_DIR, "mcp.json");
  const source = AWUI_SOURCE;
  if (!enabled) return { ...base, source, note: "The Awui harness is not enabled on this server." };
  const read = await readConfigFile(file, input.stateDir);
  if (read.problem !== null) return { ...base, source, note: read.problem };
  if (read.text === null) return { ...base, source, note: "Its agent folder has no mcp.json, so its chats reach no MCP server." };
  const reading = readMcpServers("mcpServers", read.text);
  return { ...base, source, note: reading.note, servers: reading.servers };
}

/** What this route read, said once above the list. */
const SCOPE =
  "Read from the user-level config file each harness already reads, as this server's user; a project's own .mcp.json (or .pi/mcp.json, opencode.json, .claude.json project entry) is not read here. Names, transports, and a program or a host only: never an argument, an environment value, or a header.";

/**
 * The whole inventory: one group per harness this server runs, and the Awui harness's own
 * list apart. Pure apart from the bounded file reads; a group that cannot be read says why.
 */
export async function gatherMcpInventory(input: McpInventoryInput): Promise<McpInventory> {
  // This inventory is display-only: never truncate a long discovery key into another harness's identity.
  const coding = input.harnesses.filter((harness) => harness.id !== "awui" && harness.id.length <= MAX_HARNESS_ID).slice(0, MAX_MCP_GROUPS - 1);
  const awuiEnabled = input.harnesses.some((harness) => harness.id === "awui" && harness.installed);
  const [groups, awui] = await Promise.all([Promise.all(coding.map((harness) => readHarnessGroup(input, harness))), readAwuiGroup(input, awuiEnabled)]);
  return { scope: SCOPE, groups, awui };
}
