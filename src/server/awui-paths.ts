// The Awui harness's agent folder, named once. The adapter creates it (harness/awui.ts), the
// settings dialog edits its providers (awui-settings.ts), and the read-only MCP inventory reads
// its mcp.json (mcp-inventory.ts) — three readers that must agree, and a leaf module holds the
// name without pulling any of them into the others' load order.
/** Its folder under awui's state folder: providers, the login link, sessions, and MCP servers. */
export const AWUI_AGENT_DIR = "awui-agent";
