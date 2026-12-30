import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type { ChatItem, ChatStatus, SideChatSummary } from "../../src/shared/protocol.js";
import { sideQuote } from "../../src/web/side-quote.js";
import { buildTurns } from "../../src/web/turns.js";

// The same cases as awui-view's `side_quote` (crates/awui-view/src/side.rs).
const cases = JSON.parse(readFileSync(new URL("../fixtures/view/side-quote.json", import.meta.url), "utf8")) as Array<{ name: string; side: SideChatSummary; status: ChatStatus; items: ChatItem[]; quote: string | null }>;

describe("a side chat's answer for the parent's draft", () => {
  for (const c of cases) it(c.name, () => expect(sideQuote(c.side, buildTurns(c.items, c.status))).toBe(c.quote));
});
