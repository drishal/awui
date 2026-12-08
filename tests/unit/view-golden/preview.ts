import { previewKind } from "../../../src/web/preview.js";
import type { Fn, GoldenModule } from "./types.js";

const paths = ["README.md", "src/markdown.markdown", "page.HTML", "page.htm", "a.png", "a.JPG", "a.jpeg", "a.gif", "a.webp", "a.txt", ".md", "name.", "no-extension", "a.svg", "a.png.exe", "", "/md", "dir.name/file", "dir.name/file.md", "a.tar.gz", "a.md/", "what?.md", "a he.md"];
export const golden: GoldenModule = { name: "preview", fns: { previewKind } as unknown as Record<string, Fn>, cases: paths.map((path) => ["previewKind", [path]]) };
