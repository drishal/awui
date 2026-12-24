// Dialogs and the side pane as chunks of their own: each is closed at first paint, so its code
// arrives when it is opened instead of in the main chunk (warm-lazy.ts).
import { warmLazy } from "./warm-lazy.js";

export const { Component: CommandPalette, warm: warmCommandPalette } = warmLazy(() => import("./CommandPalette.js").then((m) => m.CommandPalette));
export const { Component: ShortcutSheet, warm: warmShortcutSheet } = warmLazy(() => import("./ShortcutSheet.js").then((m) => m.ShortcutSheet));
export const { Component: WorkspacePicker, warm: warmWorkspacePicker } = warmLazy(() => import("./WorkspacePicker.js").then((m) => m.WorkspacePicker));
export const { Component: ProjectSearch, warm: warmProjectSearch } = warmLazy(() => import("./ProjectSearch.js").then((m) => m.ProjectSearch));
export const { Component: SidePane, warm: warmSidePane } = warmLazy(() => import("./SidePane.js").then((m) => m.SidePane));
