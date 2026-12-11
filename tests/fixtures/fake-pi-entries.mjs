#!/usr/bin/env node
// Synthetic Pi RPC for durable-extension state tests. No models or tools execute.
import { readFileSync, writeFileSync } from "node:fs";
import readline from "node:readline";
process.on("uncaughtException", (error) => { process.stderr.write(`Synthetic Pi: ${error.stack ?? error}\n`); process.exit(1); });

const read = () => JSON.parse(readFileSync(process.env.FAKE_PI_STATE, "utf8"));
const initial = read();
initial.session ??= { id: "session-1", entries: [], leafId: null };
initial.session.leafId ??= initial.session.entries.at(-1)?.id ?? null;
initial.spawns ??= [];
initial.spawns.push(process.argv.slice(2));
initial.commands ??= [];
writeFileSync(process.env.FAKE_PI_STATE, JSON.stringify(initial));
const respond = (id, command, data) => process.stdout.write(`${JSON.stringify({ id, type: "response", command, success: true, data })}\n`);
readline.createInterface({ input: process.stdin }).on("line", (line) => {
  const command = JSON.parse(line);
  const state = read();
  state.commands.push(command.type);
  writeFileSync(process.env.FAKE_PI_STATE, JSON.stringify(state));
  switch (command.type) {
    case "get_state": return respond(command.id, command.type, { sessionId: state.session.id, sessionName: "", model: { provider: "fake", id: "model" }, thinkingLevel: "off" });
    case "get_available_models": return respond(command.id, command.type, { models: [] });
    case "get_available_thinking_levels": return respond(command.id, command.type, { levels: [] });
    case "get_session_stats": return respond(command.id, command.type, { tokens: {} });
    case "get_messages": return respond(command.id, command.type, { messages: state.session.entries.filter((entry) => entry.type === "message").map((entry) => entry.message) });
    case "get_entries": return respond(command.id, command.type, { entries: state.session.entries, leafId: state.session.leafId });
    case "get_commands": return respond(command.id, command.type, { commands: [] });
    default: return respond(command.id, command.type, {});
  }
}).on("close", () => process.exit(0));
