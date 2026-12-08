import * as relativePath from "../../../src/shared/relative-path.js";
import type { Fn, GoldenModule } from "./types.js";

export const golden: GoldenModule = {
  name: "relative-path",
  fns: relativePath as unknown as Record<string, Fn>,
  cases: [
    ["relativePath", ["/home/me/repo/src/a.ts", "/home/me/repo"]],
    ["relativePath", ["/home/me/repo/src/a.ts", "/home/me/repo/"]],
    ["relativePath", ["/home/me/repo2/a.ts", "/home/me/repo"]],
    ["relativePath", ["/home/me/repo", "/home/me/repo"]],
    ["relativePath", ["src/a.ts", "/home/me/repo"]],
    ["relativePath", ["/home/me/repo/", "/home/me/repo"]],
  ],
};
