import type { ChatItem } from "../../../src/shared/protocol.js";
import * as promptHistory from "../../../src/web/prompt-history.js";
import type { Fn, GoldenModule } from "./types.js";

const user = (id: string, text: string): ChatItem => ({ kind: "user", id, text });
const reply = (id: string, text: string): ChatItem => ({ kind: "assistant", id, text, thinking: "", streaming: false });
const prompts = ["two\nlines", "second", "first"];
const itemList = [user("u1", " first \n"), reply("a1", "ok"), user("u2", ""), user("u3", "second"), user("u4", "second"), user("u5", "two\nlines")];

export const golden: GoldenModule = {
  name: "prompt-history",
  fns: {
    sentPrompts: promptHistory.sentPrompts,
    recallStep: ((list: string[], recall: promptHistory.Recall | null, key: "up" | "down", value: string, caret: number) => promptHistory.recallStep(list, recall, key, value, caret)) as Fn,
  },
  cases: [
    ["sentPrompts", [itemList]],
    ["sentPrompts", [[]]],
    ["sentPrompts", [[user("u1", "  \t\n"), user("u2", "A😀B\n漢"), reply("a2", "done"), user("u3", "A😀B\n漢")]]],
    ...[
      [null, "up", "", 0],
      [{ index: 0, text: "two\nlines" }, "up", "two\nlines", 0],
      [{ index: 0, text: "two\nlines" }, "up", "two\nlines", 9],
      [{ index: 0, text: "two\nlines" }, "down", "two\nlines", 0],
      [{ index: 0, text: "two\nlines" }, "down", "two\nlines", 9],
      [{ index: 0, text: "two\nlines" }, "down", "two\nlines", 4],
      [{ index: 1, text: "second" }, "up", "second", 6],
      [{ index: 2, text: "first" }, "up", "first", 5],
      [{ index: 2, text: "first" }, "down", "first", 5],
      [{ index: 1, text: "second" }, "down", "second", 6],
      [{ index: 0, text: "two\nlines" }, "down", "two\nlines", 9],
      [null, "up", "typing", 6],
      [{ index: 1, text: "second" }, "up", "second!", 7],
      [null, "down", "", 0],
      [{ index: 0, text: "two\nlines" }, "up", "two\nlines", 100],
      [{ index: 0, text: "two\nlines" }, "down", "two\nlines", 100],
    ].map(([recall, key, value, caret]): [string, unknown[]] => ["recallStep", [prompts, recall, key, value, caret]]),
    ...[
      [null, "up", "", 0],
      [{ index: 0, text: "first" }, "up", "first", 1],
      [{ index: 0, text: "first" }, "down", "first", 0],
      [{ index: 0, text: "first" }, "up", "first", 0],
      [{ index: 0, text: "A😀B\n漢" }, "up", "A😀B\n漢", 0],
      [{ index: 0, text: "A😀B\n漢" }, "up", "A😀B\n漢", 1],
      [{ index: 0, text: "A😀B\n漢" }, "up", "A😀B\n漢", 2],
      [{ index: 0, text: "A😀B\n漢" }, "up", "A😀B\n漢", 3],
      [{ index: 0, text: "A😀B\n漢" }, "up", "A😀B\n漢", 4],
      [{ index: 0, text: "A😀B\n漢" }, "up", "A😀B\n漢", 5],
      [{ index: 0, text: "A😀B\n漢" }, "down", "A😀B\n漢", 0],
      [{ index: 0, text: "A😀B\n漢" }, "down", "A😀B\n漢", 1],
      [{ index: 0, text: "A😀B\n漢" }, "down", "A😀B\n漢", 2],
      [{ index: 0, text: "A😀B\n漢" }, "down", "A😀B\n漢", 3],
      [{ index: 0, text: "A😀B\n漢" }, "down", "A😀B\n漢", 4],
      [{ index: 0, text: "A😀B\n漢" }, "down", "A😀B\n漢", 5],
      [{ index: 0, text: "A😀B\n漢" }, "down", "A😀B\n漢", 6],
      [{ index: 0, text: "A😀B\n漢" }, "down", "A😀B\n漢", 7],
    ].map(([recall, key, value, caret]): [string, unknown[]] => ["recallStep", [["A😀B\n漢"], recall, key, value, caret]]),
  ],
};
