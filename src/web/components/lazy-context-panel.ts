// The Active work panel as a chunk of its own: App draws it beside the chat, and with Live Island chosen the island's
// sections are its cards, fetched before the island is opened (warm-lazy.ts).
import { warmLazy } from "./warm-lazy.js";

export const { Component: ContextPanel, warm: warmContextPanel } = warmLazy(() => import("./ContextPanel.js").then((m) => m.ContextPanel));
