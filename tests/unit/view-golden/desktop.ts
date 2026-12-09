import { DEFAULT_PORT, ENDPOINT_FILE, expandHome, healthUrl, noteTarget, parseBackground, parseEndpoint, parseHealth, parseNotes, planLaunch, PORT_TRIES, portsFrom, targetFromLink, targetUrl, titleCount, type DesktopNote, type Probe, type Target } from "../../../src/shared/desktop.js";
import type { Fn, GoldenModule } from "./types.js";

const probes: Probe[][] = [
  [], [{ port: 4783, state: "free" }, { port: 4784, state: "awui" }],
  [{ port: 4783, state: "other" }, { port: 4784, state: "awui" }],
  [{ port: 4783, state: "other" }, { port: 4784, state: "free" }, { port: 4785, state: "free" }],
  [{ port: 4783, state: "other" }, { port: 4784, state: "other" }],
  [{ port: 4783, state: "awui" }, { port: 4784, state: "awui" }],
  [{ port: 4783, state: "free" }, { port: 4784, state: "other" }],
];
const targets: Target[] = [
  { kind: "home" }, { kind: "new" }, { kind: "sessions" },
  { kind: "prompt", text: "read src/app.ts & say hi" }, { kind: "prompt", text: "日 本 😀 !*'()" },
  { kind: "chat", chatId: "c 1" }, { kind: "chat", chatId: "pi:abc+._-" }, { kind: "room", roomId: "r1" },
];
const notes: DesktopNote[] = [
  { id: "1", kind: "done", chatId: "c1", title: "Fix tests", body: "All green" },
  { id: "2", kind: "ask", chatId: "", roomId: "r1", title: "Room", body: "Approve?" },
  { id: "3", kind: "done", chatId: "c2", roomId: "", title: "Chat", body: "Done" },
  { id: "t", kind: "done", chatId: "", title: "awui", body: "test" },
];
const links = [
  "awui://new", "awui://sessions", "awui://prompt?text=hello%20there", "awui:///prompt?prompt=hi",
  "awui://", "awui://?x=1", "awui://prompt", "https://example.com/", "not a url", "",
  "awui://chat/pi:9f8e7d6c", "awui:///chat/ab12cd34", "awui://room/r1", "awui://chat/bad key",
  "awui://chat/x/y", "awui://room/", "awui://chat?id=c1", "awui://CHAT/pi:abc", "awui:///CHAT/abc",
  "awui://prompt?text=a+b&text=second", "awui://prompt?prompt=fallback&text=first",
  "awui://prompt?text=%E2%9C%93", "awui://prompt?text=%FF", "awui://prompt?text=%", "awui://prompt?text=%ZZ",
  "awui://chat/ab%20cd", "awui://room/r%2F1", "awui:chat/abc", " awui://new\n", "awui://room/r-1_2",
  `awui://chat/${"a".repeat(160)}`, `awui://chat/${"a".repeat(161)}`, `awui://room/${"r".repeat(64)}`, `awui://room/${"r".repeat(65)}`,
];
export const golden: GoldenModule = {
  name: "desktop",
  fns: {
    constants: () => ({ defaultPort: DEFAULT_PORT, endpointFile: ENDPOINT_FILE, portTries: PORT_TRIES }),
    healthUrl, planLaunch, portsFrom, targetUrl, noteTarget, titleCount, expandHome, targetFromLink, parseBackground,
    // These two already live in awui-proto. Their fixtures cover their remaining edge cases here.
    parseEndpoint, parseHealth, parseNotes,
  } as unknown as Record<string, Fn>,
  cases: [
    ["constants", []], ["healthUrl", [4783]], ["healthUrl", [65535]],
    ...probes.map((value): [string, unknown[]] => ["planLaunch", [value]]),
    ...[[4783, undefined], [5000, 3], [5000, 0], [5000, -1], [5000, 2.5], [65535, 3]].map(([base, count]): [string, unknown[]] => ["portsFrom", [base, count]]),
    ...targets.map((target): [string, unknown[]] => ["targetUrl", ["http://127.0.0.1:4783", target]]),
    ...notes.map((note): [string, unknown[]] => ["noteTarget", [note]]),
    ...["(2) awui", "(99+) awui", "(0) awui", "() awui", "(+1) awui", "(2)awui", "awui", "awui (2)", "(2)\tawui", "(１２) awui"].map((title): [string, unknown[]] => ["titleCount", [title]]),
    ...[["~", "/home/me"], ["~/state", "/home/me"], ["~/", "/home/me"], ["~user/state", "/home/me"], ["/tmp/awui", "/home/me"], ["~/state", "C:\\Users\\me"], ["~/state", "/home/me/"], ["~/", "C:\\Users\\me\\"], ["~/state", "C:/Users/me\\"], ["~/state", ""]].map((args): [string, unknown[]] => ["expandHome", args]),
    ...links.map((link): [string, unknown[]] => ["targetFromLink", [link]]),
    ...['{"values":{"desktopBackground":false}}', '{"values":{"desktopBackground":true}}', '{"values":{}}', "nope", "null", '{"values":null}', '{"values":{"desktopBackground":0}}'].map((body): [string, unknown[]] => ["parseBackground", [body]]),
    ...['{"port":5000,"host":"127.0.0.1","pid":42}', '{"port":"5000"}', '{"port":0}', '{"port":70000}', "not json", '{"port":5000}', "null", "[]", '{"port":1.5}', '{"port":-1}', '{"port":1e3}', '{"port":1,"host":2,"pid":null}', '{"port":1,"pid":42.5}'].map((body): [string, unknown[]] => ["parseEndpoint", [body]]),
    ...['{"ok":true,"build":"2c0210d6a6"}', '{"status":"ok"}', '{"ok":false,"build":"x"}', '{"ok":true}', "<html>hello</html>", "", "null", "[]", '{"ok":true,"build":""}', '{"ok":1,"build":"x"}'].map((body): [string, unknown[]] => ["parseHealth", [body]]),
    ...[
      JSON.stringify({ now: 42, notes: [
        { id: "1", kind: "done", chatId: "c1", sessionId: null, title: "Fix tests", body: "All green", at: 1 },
        { id: "2", kind: "ask", chatId: "", roomId: "r1", title: "Room", body: "Approve?", at: 2 },
        { id: 3, kind: "done", chatId: "c2", title: "bad id", body: "" }, "junk",
      ] }),
      "<html>", '{"notes":[]}', "null", "[]", '{"notes":[],"now":"42"}', '{"notes":[],"now":42.5}',
      JSON.stringify({ now: 42, notes: [{ id: "long", kind: "done", chatId: "c", roomId: "", title: "x".repeat(201), body: "日".repeat(501) }] }),
    ].map((body): [string, unknown[]] => ["parseNotes", [body]]),
  ],
};
