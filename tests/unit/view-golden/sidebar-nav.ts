import { sidebarFolded, sidebarKey, sidebarParentKey, sidebarRows, sidebarSelectedIndex, sidebarTabRow, sidebarProjects, projectOpen, nestDelegated } from "../../../vendor/tern/src/atui/sidebar-nav.js";
import { asHarnessId } from "../../../src/shared/protocol.js";
import type { ProjectSession, SessionsOverview, WorkspaceInfo } from "../../../src/shared/protocol.js";
import type { GroupOptions } from "../../../src/web/session-groups.js";
import type { Fn, GoldenModule } from "./types.js";

const workspace = (id: string): WorkspaceInfo => ({ id, path: `/${id}`, name: id });
const session = (id: string, workspaceId: string, extra: Partial<ProjectSession> = {}): ProjectSession => ({ id, title: id, harnessId: asHarnessId("pi"), workspaceId, updatedAt: "2026-12-09T12:00:00Z", ...extra });
const parent = session("parent", "tree", { liveChatId: "live-parent", status: "running" });
const child = session("child", "tree", { liveChatId: "live-child", lineage: { kind: "delegate", taskId: "task", parentChatId: "live-parent", parentTitle: "Parent", depth: 1 } });
const other = session("other", "notes", { pinned: true });
const asking = session("asking", "tree", { asking: true, id: "asking" });
const overview: SessionsOverview = { workspaces: [workspace("tree"), workspace("notes"), workspace("empty")], sessions: [child, parent, other, asking], errors: [] };
const options: GroupOptions = { currentId: "tree", query: "", harnessId: "pi", now: Date.parse("2026-12-10T12:00:00Z") };
const rows = sidebarRows(overview, options, new Set());
const mixed = sidebarRows(overview, options, new Set(["shut:working"]));
const indexed = (selected: typeof rows, index: number) => [sidebarKey(selected[index], index, selected), sidebarParentKey(selected, selected[index]), sidebarTabRow(selected, index) ?? null];
const folded = sidebarFolded(new Set(), rows.find((row) => row.kind === "project" && row.workspace.id === "notes")!, "tree");

export const golden: GoldenModule = {
  name: "sidebar-nav",
  fns: {
    sidebarRows: (source: SessionsOverview, opts: GroupOptions, fold: string[]) => sidebarRows(source, opts, new Set(fold)),
    projectOpen: (fold: string[], id: string, current: boolean) => projectOpen(new Set(fold), id, current),
    nestDelegated,
    sidebarProjects: (source: SessionsOverview, opts: GroupOptions) => sidebarProjects(source, opts).map(({ workspace, sessions }) => ({ workspace, sessions })),
    sidebarSelectedIndex: ((selectedRows: typeof rows, key: string | null) => sidebarSelectedIndex(selectedRows, key)) as Fn,
    sidebarFolded: (fold: string[], row: (typeof rows)[number], current: string | null) => [...sidebarFolded(new Set(fold), row, current)].sort(),
    sidebarKey: (index: number) => sidebarKey(rows[index], index, rows),
    sidebarParentKey: (index: number) => sidebarParentKey(rows, rows[index]),
    sidebarTabRow: (index: number) => sidebarTabRow(rows, index) ?? null,
    indexed,
    folded: () => [...folded].sort(),
  },
  cases: [
    ["sidebarRows", [overview, options, []]],
    ["sidebarRows", [overview, options, ["shut:working"]]],
    ["sidebarRows", [overview, options, ["shut:project:notes"]]],
    ["sidebarRows", [overview, { ...options, currentId: "notes", query: "other", harnessId: "all" }, []]],
    ["sidebarProjects", [overview, options]],
    ["nestDelegated", [[child, parent]]],
    ["nestDelegated", [[{ ...child, lineage: null }, parent]]],
    ["sidebarKey", [0]],
    ["sidebarKey", [3]],
    ["sidebarKey", [6]],
    ["sidebarParentKey", [2]],
    ["sidebarTabRow", [0]],
    ["sidebarTabRow", [1]],
    ["sidebarTabRow", [6]],
    ["sidebarTabRow", [rows.length - 1]],
    ["sidebarSelectedIndex", [rows, "s:parent:1"]],
    ["sidebarSelectedIndex", [rows, "project:missing"]],
    ["sidebarSelectedIndex", [rows, null]],
    ["sidebarFolded", [["shut:working"], rows.find((row) => row.kind === "section" && row.id === "working"), "tree"]],
    ["sidebarFolded", [[], rows.find((row) => row.kind === "session")!, "tree"]],
    ["sidebarFolded", [["open:project:notes"], rows.find((row) => row.kind === "project" && row.workspace.id === "notes"), "tree"]],
    ["folded", []],
    ["projectOpen", [["shut:project:tree", "open:project:tree"], "tree", true]],
    ["projectOpen", [[], "tree", true]],
    ["projectOpen", [[], "notes", false]],
    ["indexed", [rows, 3]],
    ["indexed", [mixed, 3]],
  ],
};
