import { clampInteractionFormHeight, interactionFormDocument, INTERACTION_FORM_CANCEL, INTERACTION_FORM_HEIGHT, INTERACTION_FORM_SUBMIT, readInteractionFormCancel, readInteractionFormHeight, readInteractionFormSubmit } from "../../../src/shared/interaction-form.js";
import type { GoldenModule } from "./types.js";

const messages: unknown[] = [
  null, [], "message", {}, { method: "other", data: {} },
  { method: INTERACTION_FORM_SUBMIT, data: { t1: ["a", "b"], notes: "keep", count: 2, bad: { nested: true }, long: "x".repeat(100_001), gone: null } },
  { method: INTERACTION_FORM_SUBMIT, data: { "": "drop", ["x".repeat(201)]: "drop", good: 1, "é": "unicode", arr: Array.from({ length: 1001 }, () => "a"), empty: [] } },
  { method: INTERACTION_FORM_SUBMIT, data: Object.fromEntries([...Array.from({ length: 500 }, (_, i) => [`n${i}`, i]), ["extra", "excluded"]]) },
  { method: INTERACTION_FORM_CANCEL }, { method: INTERACTION_FORM_CANCEL, data: [] },
  { method: INTERACTION_FORM_HEIGHT, height: 240 }, { method: INTERACTION_FORM_HEIGHT, height: -1 }, { method: INTERACTION_FORM_HEIGHT, height: 0 }, { method: INTERACTION_FORM_HEIGHT, height: null },
];
const cases: Array<[string, unknown[]]> = [
  ...[-20, 0, 20, 139, 140, 332.5, 333.4, 333.5, 559.6, 560, 10_000].map((height): [string, unknown[]] => ["clampInteractionFormHeight", [height]]),
  ["interactionFormDocument", ["<form><input name=\"q\"></form><script>alert(1)</script>", "abc123"]],
  ["interactionFormDocument", ["<base href=\"https://evil.test/\"><meta http-equiv=\"refresh\" content=\"0;url=https://evil.test/\"><form><input name=\"q\"></form>", "abc123"]],
  ["interactionFormDocument", ["<META content=\"a>b\" http-equiv=\"refresh\"><BASE x=\"\"><form><textarea required></textarea></form>", "nonce-😀"]],
  ...messages.flatMap((message): Array<[string, unknown[]]> => [["readInteractionFormSubmit", [message]], ["readInteractionFormCancel", [message]], ["readInteractionFormHeight", [message]]]),
];
export const golden: GoldenModule = { name: "interaction-form", fns: { clampInteractionFormHeight, interactionFormDocument, readInteractionFormSubmit, readInteractionFormCancel, readInteractionFormHeight }, cases };
