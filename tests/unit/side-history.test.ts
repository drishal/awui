import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type { ChatItem, SideChatSummary } from "../../src/shared/protocol.js";
import { inheritedTurns } from "../../src/web/side-history.js";
import { buildTurns } from "../../src/web/turns.js";

// The same cases as awui-view's `side::inherited` (crates/awui-view/src/side.rs).
const cases = JSON.parse(readFileSync(new URL("../fixtures/side-history.json", import.meta.url), "utf8")) as Array<{ name: string; side: SideChatSummary; cut: boolean; items: ChatItem[]; inherited: number }>;

describe("where a side chat's own turns begin", () => {
  for (const c of cases) it(c.name, () => expect(inheritedTurns(c.side, buildTurns(c.items, "idle"), c.cut)).toBe(c.inherited));
});
