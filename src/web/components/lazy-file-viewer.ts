// The file viewer as a chunk of its own, fetched as soon as a row that opens it is there (warm-lazy.ts), so it pours out
// of the row that was pressed in the next frame.
import { warmLazy } from "./warm-lazy.js";

export const { Component: FileViewer, warm: warmFileViewer } = warmLazy(() => import("./FileViewer.js").then((m) => m.FileViewer));
