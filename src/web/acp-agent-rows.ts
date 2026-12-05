// The Settings ACP editor keeps arguments and environment lines as strings.
// Its public values and its outgoing patches use their protocol shapes. Only
// names are carried: a blank environment value means "keep the secret".
import type { AcpAgentPatch, AcpAgentSettings } from "../shared/protocol.js";

export interface AcpAgentRow {
  id: string;
  name: string;
  command: string;
  args: string;
  env: string;
  authMethod: string;
}

export function settingsToAcpRow(agent: AcpAgentSettings): AcpAgentRow {
  return { id: agent.id, name: agent.name === agent.id ? "" : agent.name, command: agent.command, args: agent.args.join("\n"), env: agent.envNames.map((name) => `${name}=`).join("\n"), authMethod: agent.authMethod ?? "" };
}

export function patchToAcpRow(patch: AcpAgentPatch): AcpAgentRow {
  const env = Object.keys(patch.env ?? {}).map((name) => `${name}=`).join("\n");
  return { id: patch.id, name: patch.name ?? "", command: patch.command, args: patch.args?.join("\n") ?? "", env, authMethod: patch.authMethod ?? "" };
}

export function acpRowToPatch(row: AcpAgentRow): AcpAgentPatch {
  const env: Record<string, string> = {};
  for (const line of row.env.split("\n")) {
    const at = line.indexOf("=");
    const name = (at >= 0 ? line.slice(0, at) : line).trim();
    const value = at >= 0 ? line.slice(at + 1).trim() : "";
    if (name) env[name] = value;
  }
  return { id: row.id.trim(), ...(row.name.trim() ? { name: row.name.trim() } : {}), command: row.command.trim(), ...(row.args.trim() ? { args: row.args.split("\n") } : {}), ...(Object.keys(env).length > 0 ? { env } : {}), authMethod: row.authMethod.trim() || null };
}
