// The Settings dialog's Connectors section (the bot interface's Phase 3 §9): which MCP servers
// each harness is set up to reach, read from that harness's own user-level config, and the Awui
// harness's own list apart — its isolated agent folder is where a bot's chat finds connectors.
// Read-only by design: there is no catalogue, no key field, and no button that changes a server.
// The server answers with a name, a transport, and a program or a host (mcp-inventory.ts never
// copies an argument, an environment value, or a header), so this panel only draws rows; the
// grouping, the words for a missing file, and the caps are the server's own.
import { useEffect, useRef, useState } from "react";
import type { McpInventory, McpInventoryGroup, McpServerEntry } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";

/** The dialog's section ids (SettingsDialog's own list); this panel is one of them. */
export type SectionIdOf = string;

/** How a row says what a server is: its transport and the program or host, never its arguments. */
function transportWords(server: McpServerEntry): string {
  if (server.transport === "unknown") return "transport not stated";
  if (server.transport === "http") return server.target === "" ? "HTTP endpoint" : `HTTP · ${server.target}`;
  return server.target === "" ? "stdio" : `stdio · ${server.target}`;
}

/** The marks after a server's own line: off, and awui's own rather than a connector of the user's. */
function marks(server: McpServerEntry): string {
  return [server.disabled ? "off" : "", server.awuiOwn ? "awui's own" : ""].filter(Boolean).join(" · ");
}

function ServerRow({ server, row }: { server: McpServerEntry; row: string }) {
  const mark = marks(server);
  return (
    <div className="form-row" data-settings-row={row}>
      <span className="form-row-text">
        <span className="form-label">{server.name}</span>
        <span className="form-desc">{server.target === "" && server.transport === "unknown" ? "No command or URL in its entry" : transportWords(server)}</span>
      </span>
      {mark === "" ? null : <span className="form-desc">{mark}</span>}
    </div>
  );
}

/** One harness's card: what it is set up to reach, or why awui has nothing to show for it. */
function HarnessCard({ group }: { group: McpInventoryGroup }) {
  const count = group.servers.length === 1 ? "1 server" : `${group.servers.length} servers`;
  return (
    <div className="form-card">
      <div className="form-row" data-settings-row={`connector-${group.harnessId}`}>
        <span className="form-row-text">
          <span className="form-label">{group.displayName}</span>
          <span className="form-desc">{group.source === null ? "awui cannot read this harness's MCP setup" : group.source}</span>
        </span>
        <span className="form-desc">{group.installed ? count : "not installed"}</span>
      </div>
      {group.servers.map((server, i) => (
        <ServerRow key={`${server.name}-${i}`} server={server} row={`connector-${group.harnessId}-${i}`} />
      ))}
      {group.note === null ? null : <NoteRow text={group.note} />}
    </div>
  );
}
/** A card's own line: why the list is short or empty, in the card's own padding. */
function NoteRow({ text }: { text: string }) {
  return (
    <div className="form-row is-stack">
      <span className="form-row-text">
        <span className="form-desc">{text}</span>
      </span>
    </div>
  );
}

export function ConnectorsPanel({ current, onLoaded }: { current: SectionIdOf; onLoaded?: () => void }) {
  const [inventory, setInventory] = useState<McpInventory | null>(null);
  const [error, setError] = useState<string | null>(null);
  // The callback changes with the dialog's render; a ref keeps it from re-running the one read.
  const loaded = useRef(onLoaded);
  loaded.current = onLoaded;

  useEffect(() => {
    void api<McpInventory>("/api/mcp/inventory")
      .then((answer) => {
        setInventory(answer);
        // The dialog's search index reads the rows off the page, so it is rebuilt once these exist.
        loaded.current?.();
      })
      .catch((e: unknown) => setError(errorText(e)));
  }, []);

  return (
    <section className="form-section" id="settings-panel-connectors" role="tabpanel" aria-labelledby="settings-connectors" hidden={current !== "connectors"}>
      <h3 id="settings-connectors">Connectors</h3>
      <p className="form-note">
        The MCP servers each harness is set up to reach, read from that harness's own user-level config file. Read-only: awui starts no server to ask it anything, and never shows an argument, an environment value, or a header.
      </p>
      {error !== null ? (
        <p className="notice notice-error" role="alert">
          {error}
        </p>
      ) : inventory === null ? (
        <p className="form-note">Reading…</p>
      ) : (
        <>
          <p className="form-note">{inventory.scope}</p>
          <div className="form-card">
            <div className="form-row" data-settings-row="connector-awui">
              <span className="form-row-text">
                <span className="form-label">Awui harness</span>
                <span className="form-desc">{inventory.awui.source ?? "its agent folder"}</span>
              </span>
              <span className="form-desc">{inventory.awui.servers.length === 1 ? "1 server" : `${inventory.awui.servers.length} servers`}</span>
            </div>
            {inventory.awui.servers.map((server, i) => (
              <ServerRow key={`${server.name}-${i}`} server={server} row={`connector-awui-${i}`} />
            ))}
            {inventory.awui.note === null ? null : <NoteRow text={inventory.awui.note} />}
          </div>
          <p className="form-note">
            A bot's own chat reaches only the servers in that folder, which is awui's own agent folder rather than your <code>~/.pi/agent</code>. The render page and the delegation tools are harness
            extensions, not servers, so they are not listed.
          </p>
          {inventory.groups.map((group) => (
            <HarnessCard key={group.harnessId} group={group} />
          ))}
        </>
      )}
    </section>
  );
}
