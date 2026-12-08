import * as mentions from "../../../src/web/room-mentions.js";
import type { RoomMemberView } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const member = (id: string, handle: string, rank: number, enabled = true): RoomMemberView => ({ id, botId: `bot-${id}`, name: id.toUpperCase(), handle, rank, canLead: true, consultable: true, consultants: [], enabled, accent: null, harnessId: "pi", model: null, thinkingLevel: null, role: "", permissionMode: null });
const roster = [member("m1", "atlas", 0), member("m2", "scout", 1), member("m3", "skeptic", 2), member("m4", "off", 3, false)];
const tied = [member("z", "zulu", 1), member("a", "alpha", 1)];
const range = (text: string, caret: number) => mentions.mentionRange(text, caret);

export const golden: GoldenModule = {
  name: "room-mentions",
  fns: { ...mentions, insertMention: mentions.insertMention } as unknown as Record<string, Fn>,
  cases: [
    ...["@sc", "compare @ske", "me@example.com", "a@b", "done@", "(@scout)", "@scout more", "@a.b", "hi @", "hello", "@a_b-c", "@a-b_c", "", "@", "a @", "a  @s", "a\n@foo", "a\t@foo", "a@nonasciié", "@a😀", "@a-b@c-d", "email me @yes", "email@no.com"].flatMap((text): Array<[string, unknown[]]> => [0, 1, 3, 9, 12, 14, text.length, text.length + 5].map((caret) => ["mentionRange", [text, caret]])),
    ["mentionRange", [`@${"a".repeat(32)}`, 33]],
    ["mentionRange", [`@${"a".repeat(33)}`, 34]],
    ["mentionRange", [`@${"a".repeat(40)}`, 41]],
    ["mentionRange", ["compare @ske", 9]],
    ["mentionRange", ["compare @ske", 8]],
    ...["", "s", "SC", "off", "at", "a", "x", "unknown", "atl"].map((query): [string, unknown[]] => ["matchMembers", [roster, query]]),
    ["matchMembers", [tied, ""]],
    ["matchMembers", [[], ""]],
    ["matchMembers", [[member("m", "disabled", 0, false)], ""]],
    ...["@sc", "ask @sc and wait", "hi @a", "before @a after", "@a ", "a @x"].map((text): [string, unknown[]] => ["insertMention", [text, range(text, text.indexOf("@") + 2), "scout"]]),
    ["insertMention", ["@sc", { start: 0, end: 3, query: "sc" }, "scout"]],
    ...["@atlas and @skeptic, not me@home.com", "x @a", "hello room", "@a@b", "@a_b-c", "@1", "@-bad", "@_bad", "@a.b", "@a😀", "x @1 also@two @a_b-c", "@a\n@b", "@a\t@b", " @a", "@", "@a @"].map((text): [string, unknown[]] => ["mentionTokens", [text]]),
    ["mentionTokens", [`@${"a".repeat(32)}`]],
    ["mentionTokens", [`@${"a".repeat(33)}`]],
    ...["@skeptic @atlas compare", "@ghost @off", "@Atlas @atlas", "hello room", "@a_b-c", "@off @off @nope @nope", "@atlas@skeptic"].map((text): [string, unknown[]] => ["resolveMentions", [text, roster]]),
    ["resolveMentions", [Array.from({ length: 24 }, () => "@Atlas").join(" "), roster]],
    ["resolveMentions", ["@atlas", []]],
    ["resolveMentions", ["@zulu @alpha @atlas", tied]],
    ...["Atlas Prime", "  Scout!! ", "!!!", "", "!!!alphabet!!", "a".repeat(60), "Chief of staff", "Review-er", "one.two three", "already-valid", "with_underscore", "A/B C", "!!!A!!!", "café", "a-b_c", "研究"].map((name): [string, unknown[]] => ["handleFrom", [name]]),
  ],
};
