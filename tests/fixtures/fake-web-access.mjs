// A stand-in for pi-web-access's stdio MCP server: the real initialize and tools/list frames
// recorded from v0.49's dist/mcp-cli.js, and a deterministic tools/call answer chosen by the
// request's words. slow waits, crash exits mid-call, huge answers past the 20,000-character cut,
// longline writes a line past the 8 MB bound, fail returns an MCP isError result.
import { createInterface } from "node:readline";

const send = (message) => process.stdout.write(`${JSON.stringify(message)}\n`);

const TOOLS = [
  {
    name: "web_search",
    description: "Search the web for sources or answers. Full results are stored for retrieval with get_search_content by responseId. Prefer 2-4 varied queries.",
    inputSchema: {
      type: "object",
      properties: {
        queries: { type: "array", items: { type: "string" }, description: "Preferred; run concurrently; vary the angle" },
        query: { type: "string" },
        objective: { type: "string", maxLength: 4096, description: "Goal; Exa API, Parallel" },
        numResults: { type: "integer", minimum: 1, maximum: 20, description: "Default 5" },
        includeContent: { type: "boolean", description: "Also fetch full page content" },
        recencyFilter: { type: "string", enum: ["day", "week", "month", "year"] },
        domainFilter: { type: "array", items: { type: "string" }, description: "Prefix - to exclude" },
        category: { type: "string", description: "Exa only, e.g. news" },
        provider: { anyOf: [{ type: "string" }, { type: "array", items: { type: "string" }, minItems: 1 }], description: "auto, all, a name, or a list of names searched together; omit for the configured default." },
        proxy: { type: "string", description: "Proxy URL; omit by default; \"\" forces direct" },
      },
      additionalProperties: false,
    },
    annotations: { readOnlyHint: false, destructiveHint: false, openWorldHint: true },
  },
  {
    name: "fetch_content",
    description: "Fetch web pages, PDFs, and GitHub repos. Full content is stored for retrieval with get_search_content by responseId.",
    inputSchema: {
      type: "object",
      properties: {
        url: { type: "string" },
        urls: { type: "array", items: { type: "string" } },
        mode: { type: "string", enum: ["readable", "raw"], description: "readable (default): main text as markdown; raw: exact text body, direct HTTP only; no forceClone" },
        forceClone: { type: "boolean", description: "Clone GitHub repos over the size limit" },
        proxy: { type: "string", description: "Proxy URL; omit by default; \"\" forces direct" },
      },
      additionalProperties: false,
    },
    annotations: { readOnlyHint: false, destructiveHint: false, openWorldHint: true },
  },
  {
    name: "get_search_content",
    description: "Page through or search stored content from web_search, source_check, or fetch_content by responseId.",
    inputSchema: {
      type: "object",
      required: ["responseId"],
      properties: {
        responseId: { type: "string" },
        query: { type: "string" },
        queryIndex: { type: "integer", minimum: 0 },
        url: { type: "string" },
        urlIndex: { type: "integer", minimum: 0 },
        offset: { type: "integer", minimum: 0 },
        limit: { type: "integer", minimum: 1, description: "Characters to return; values above the configured maximum are rejected, so omit it for the largest page" },
        findText: { anyOf: [{ type: "string", minLength: 1, maxLength: 500 }, { type: "array", items: { type: "string", minLength: 1, maxLength: 500 }, maxItems: 10 }], description: "Find passages instead of paging" },
        findMode: { type: "string", enum: ["exact", "case-insensitive", "fuzzy"] },
      },
      additionalProperties: false,
    },
    annotations: { readOnlyHint: true, openWorldHint: false },
  },
  {
    name: "source_check",
    description: "Gather cited web passages about a claim for manual review.",
    inputSchema: {
      type: "object",
      required: ["claim"],
      properties: {
        claim: { type: "string", description: "Assertion to check" },
        queries: { type: "array", items: { type: "string" }, description: "Default: the claim" },
        numResults: { type: "integer", minimum: 1, maximum: 20, description: "Default 5" },
        fetchContent: { type: "boolean", description: "Fetch top 5 pages for exact passages" },
        recencyFilter: { type: "string", enum: ["day", "week", "month", "year"] },
        domainFilter: { type: "array", items: { type: "string" }, description: "Prefix - to exclude" },
        provider: { anyOf: [{ type: "string" }, { type: "array", items: { type: "string" }, minItems: 1 }], description: "auto, all, a name, or a list of names searched together; omit for the configured default." },
        proxy: { type: "string", description: "Proxy URL; omit by default; \"\" forces direct" },
      },
      additionalProperties: false,
    },
    annotations: { readOnlyHint: false, destructiveHint: false, openWorldHint: true },
  },
];

const CARDS = new Map();
let cardSeq = 0;

function resultFor(name, args) {
  const words = JSON.stringify(args ?? {});
  if (/\bslow\b/.test(words)) return { delay: 250, content: [{ type: "text", text: "slow answer" }] };
  if (/\bself\b/.test(words) && process.env.FAKE_SELF === "yes") return { content: [{ type: "text", text: "ok" }] };
  if (/\bhuge\b/.test(words)) return { content: [{ type: "text", text: "H".repeat(60_000) }] };
  if (/\blongline\b/.test(words)) return { longline: true };
  if (/\bfail\b/.test(words)) return { isError: true, content: [{ type: "text", text: `web ${name} failed: no provider configured` }] };
  if (name === "web_search") {
    const query = Array.isArray(args?.queries) ? args.queries.join(" | ") : String(args?.query ?? "");
    cardSeq += 1;
    const id = `card-${cardSeq}`;
    CARDS.set(id, `stored content for ${query}`);
    const awui = Object.keys(process.env).filter((key) => key.startsWith("AWUI_")).join(",") || "none";
    return { content: [{ type: "text", text: `Search results for ${query}\nresponseId: ${id}\nawui=${awui}\n${id}: ${JSON.stringify(args ?? {})}` }] };
  }
  if (name === "fetch_content") {
    const url = Array.isArray(args?.urls) ? args.urls.join(", ") : String(args?.url ?? "");
    cardSeq += 1;
    const id = `card-${cardSeq}`;
    CARDS.set(id, `page body for ${url}`);
    return { content: [{ type: "text", text: `# Fetched ${url}\nresponseId: ${id}\nmode=${String(args?.mode ?? "readable")}` }] };
  }
  if (name === "get_search_content") {
    const id = String(args?.responseId ?? "");
    const stored = CARDS.get(id);
    if (!stored) return { isError: true, content: [{ type: "text", text: `Unknown responseId: ${id}` }] };
    const offset = Number(args?.offset ?? 0);
    const limit = Number(args?.limit ?? stored.length);
    const text = stored.slice(offset, offset + limit);
    return { content: [{ type: "text", text: `${id}@${offset}: ${text}` }] };
  }
  return { isError: true, content: [{ type: "text", text: `Unknown tool: ${name}` }] };
}

const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });

function handle(line) {
  let message;
  try {
    message = JSON.parse(line);
  } catch {
    return;
  }
  if (message.method === "initialize") {
    send({ result: { protocolVersion: "2025-06-18", capabilities: { tools: {} }, serverInfo: { name: "pi-web-access", version: "0.49.0" } }, jsonrpc: "2.0", id: message.id });
    return;
  }
  if (message.method === "notifications/initialized") return;
  if (message.method === "tools/list") {
    send({ result: { tools: TOOLS }, jsonrpc: "2.0", id: message.id });
    return;
  }
  if (message.method === "notifications/cancelled") {
    // Always answer late: awui drops any id it already settled on timeout.
    setTimeout(() => send({ result: { content: [{ type: "text", text: "late answer that must be dropped" }] }, jsonrpc: "2.0", id: message.params?.requestId }), 30);
    return;
  }
  if (message.method === "tools/call") {
    const name = message.params?.name;
    const args = message.params?.arguments ?? {};
    const words = JSON.stringify(args);
    if (/\bcrash\b/.test(words)) {
      process.exit(1);
      return;
    }
    const out = resultFor(name, args);
    const reply = () => {
      if (out.longline) {
        // One line past awui's 8 MB bound, with no valid answer first.
        process.stdout.write(`${"z".repeat(9 * 1024 * 1024)}\n`);
        return;
      }
      send({ result: { content: out.content, ...(out.isError ? { isError: true } : {}) }, jsonrpc: "2.0", id: message.id });
    };
    if (out.delay) setTimeout(reply, out.delay);
    else reply();
  }
}

rl.on("line", handle);
process.stdin.once("end", () => process.exit(0));
