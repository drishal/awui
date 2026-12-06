// Coverage meter: every wire route in the generated table must have been
// driven by at least one case in this run, or carry a reason in todo.json.
// This file is last in the contract sequencer's order, so the case log is full.
import { readFileSync } from "node:fs";
import path from "node:path";
import { expect, it } from "vitest";
import { routeId, routes } from "./support.js";

const file = process.env.AWUI_CONTRACT_COVERAGE;
if (!file) throw new Error("AWUI_CONTRACT_COVERAGE is not set; run npm run test:contract");

const all = routes();
const driven = new Set<string>();
for (const line of readFileSync(file, "utf8").split("\n")) {
  if (!line.trim()) continue;
  const entry = JSON.parse(line) as { method: string; path: string };
  driven.add(`${entry.method} ${entry.path}`);
}

const todoFile = path.resolve(import.meta.dirname, "todo.json");
const todo = (JSON.parse(readFileSync(todoFile, "utf8")) as { todo: Array<{ method: string; path: string; reason: string }> }).todo;

it("has a case or a stated reason for every generated route", () => {
  const known = new Set(all.map(routeId));
  const reasons = new Map<string, string>();
  for (const entry of todo) {
    expect(known.has(`${entry.method} ${entry.path}`), `todo names a route that no longer exists: ${entry.method} ${entry.path}`).toBe(true);
    expect(entry.reason.trim().length).toBeGreaterThan(0);
    expect(reasons.has(`${entry.method} ${entry.path}`), `duplicate todo entry: ${entry.method} ${entry.path}`).toBe(false);
    reasons.set(`${entry.method} ${entry.path}`, entry.reason);
  }
  const missing = all.filter((route) => !driven.has(routeId(route)) && !reasons.has(routeId(route))).map(routeId);
  expect(missing, `${missing.length} routes have no case and no todo reason`).toEqual([]);
  console.log(`contract routes: ${all.length}; driven: ${driven.size}; excused: ${reasons.size}`);
});
