import type { ProjectSession, SessionsOverview, WorkspaceInfo } from "../../../src/shared/protocol.js";
import { asHarnessId } from "../../../src/shared/protocol.js";
import type { GroupOptions } from "../../../src/web/session-groups.js";
import * as recentView from "../../../src/web/recent-view.js";
import { NOW, type Fn, type GoldenModule } from "./types.js";

const at = (daysAgo: number) => new Date(NOW - daysAgo * 86_400_000).toISOString();
const ws = (id: string, name = id): WorkspaceInfo => ({ id, path: `/work/${id}`, name });
const s = (id: string, workspaceId: string, extra: Partial<ProjectSession> = {}): ProjectSession => ({ id, harnessId: asHarnessId("pi"), title: id, updatedAt: at(0), workspaceId, ...extra });
const overview: SessionsOverview = {
  workspaces: [ws("webui", "awui"), ws("wt", "awui-feature"), ws("notes", "Notes")],
  sessions: [
    s("asking", "wt", { liveChatId: "c1", status: "running", asking: true }),
    s("running", "webui", { liveChatId: "c2", status: "running", updatedAt: at(0) }),
    s("settled", "webui", { settled: true, updatedAt: at(1) }),
    s("snoozed", "wt", { snoozedUntil: NOW + 3_600_000, updatedAt: at(2) }),
    s("archived", "notes", { archived: true, updatedAt: at(3) }),
    s("plain-main", "webui", { updatedAt: at(4) }),
    s("plain-feature", "wt", { origin: "agent", updatedAt: at(9) }),
    s("routine", "notes", { origin: "routine", updatedAt: at(13) }),
    s("other", "webui", { harnessId: asHarnessId("omp"), updatedAt: at(0) }),
    s("undated", "notes", { updatedAt: null }),
  ],
  errors: [],
  checkouts: {
    webui: { repo: "awui", branch: "main", primary: true },
    wt: { repo: "awui", branch: "feat/sidebar", primary: false },
  },
};
const opts: GroupOptions & { activeIds?: string[]; utcOffsetMs?: number } = { currentId: "webui", query: "", harnessId: "pi", now: NOW, activeIds: [], utcOffsetMs: 0 };
const activeOpts = (options: typeof opts) => ({ ...options, isActive: (session: ProjectSession) => options.activeIds?.includes(session.id) ?? false });
const many = { ...overview, sessions: Array.from({ length: 35 }, (_, i) => s(`r${String(i).padStart(2, "0")}`, "webui")) };

export const golden: GoldenModule = {
  name: "recent-view",
  fns: {
    projectTag: recentView.projectTag,
    pageThatFits: recentView.pageThatFits,
    recentRows: ((overview: SessionsOverview, options: typeof opts, limit?: number, folded?: string[]) => {
      const zone = process.env.TZ;
      process.env.TZ = "UTC";
      try { return recentView.recentRows(overview, activeOpts(options), limit, folded); }
      finally {
        if (zone === undefined) delete process.env.TZ;
        else process.env.TZ = zone;
      }
    }) as Fn,
  },
  cases: [
    ["projectTag", [overview, s("tag", "webui")]],
    ["projectTag", [overview, s("tag", "wt")]],
    ["projectTag", [overview, s("tag", "notes")]],
    ["projectTag", [overview, s("tag", "gone")]],
    ["recentRows", [overview, opts]],
    ["recentRows", [overview, { ...opts, showArchived: true, showSettled: true, showSnoozed: true }]],
    ["recentRows", [overview, { ...opts, harnessId: "all" }]],
    ["recentRows", [overview, { ...opts, query: "PLAIN" }]],
    ["recentRows", [many, opts]],
    ["recentRows", [many, opts, 1]],
    ["recentRows", [many, opts, 32]],
    ["recentRows", [many, opts, 35]],
    ["recentRows", [many, opts, 0]],
    ["recentRows", [{ workspaces: [], sessions: [s("alone", "gone")], errors: [] }, opts]],
    ["recentRows", [overview, { ...opts, harnessId: "all" }, 12, ["today"]]],
    ["recentRows", [overview, opts, 1, ["last-week", "undated"]]],
    ["recentRows", [overview, { ...opts, query: "PLAIN" }, 12, ["today", "last-week"]]],
    ["recentRows", [many, opts, 12, ["today"]]],
    ["pageThatFits", [[{ key: "today", count: 3 }, { key: "yesterday", count: 0 }, { key: "last-week", count: 80 }], 900, { row: 29, heading: 34 }]],
    ["pageThatFits", [[{ key: "today", count: 80 }], 100, { row: 29, heading: 34 }]],
    ["pageThatFits", [[{ key: "today", count: 80 }], -100, { row: 29, heading: 34 }]],
    ["pageThatFits", [[{ key: "today", count: 80 }], 900, { row: 0, heading: 0 }]],
  ],
};
