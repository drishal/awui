import { homePath, middlePath, shortPath } from "../../../src/web/project-path.js";
import { wellFormed, type Fn, type GoldenModule } from "./types.js";

const HOME = "/home/drisha";
const paths = [
  `${HOME}/projects/dotfiles`, HOME, "/srv/projects/dotfiles", "/home/drishal-other/x",
  "~/projects/dotfiles", "~/projects/awui/.awui/worktrees/branch-very-long",
  "/srv/projects/awui/.awui/worktrees/branch", "~/projects/a-folder-name-that-goes-on-and-on",
  "/tmp/awui-sand-9f2c/projects/alpha", `${HOME}/dotfiles`, "~/x", "relative/path/here",
  "~/", "~/a", "~/a/b/c/d/e/f/g/h/i/j/k", "/single", "one", "", "~/projects/漢字/工程",
];
const maxes = [12, 16, 18, 20, 24, 30, 40, 60, 4, 2, 1, 0];

export const golden: GoldenModule = {
  name: "project-path",
  fns: { homePath: homePath, middlePath: middlePath, shortPath: shortPath } as unknown as Record<string, Fn>,
  cases: [
    ...paths.map((full): [string, unknown[]] => ["homePath", [wellFormed(full), HOME]]),
    ...paths.map((full): [string, unknown[]] => ["homePath", [wellFormed(full), ""]]),
    ...paths.map((full): [string, unknown[]] => ["homePath", [wellFormed(full), `${HOME}/`]]),
    ...paths.flatMap((text) => maxes.map((max): [string, unknown[]] => ["middlePath", [wellFormed(text), max]])),
    ...paths.flatMap((full) => maxes.map((max): [string, unknown[]] => ["shortPath", [wellFormed(full), HOME, max]])),
    ...paths.map((full): [string, unknown[]] => ["shortPath", [wellFormed(full), "", 30]]),
  ],
};
