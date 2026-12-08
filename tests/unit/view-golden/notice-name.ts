import type { ProjectSession, WorkspaceInfo } from "../../../src/shared/protocol.js";
import { noticeText } from "../../../src/web/notice-name.js";
import type { Fn, GoldenModule } from "./types.js";

const workspaces = [{ id: "ws-demo", path: "/tmp/demo", name: "demo" }] as WorkspaceInfo[];
const now = Date.UTC(2026, 0, 1, 12, 0, 0);
const session = (id: string, title: string, over: Partial<ProjectSession> = {}): ProjectSession => ({ id, harnessId: "fake", title, updatedAt: new Date(now - 7 * 60_000).toISOString(), workspaceId: "ws-demo", ...over } as ProjectSession);
const only = session("fake:a", "tidy the dock");
const mine = session("fake:a", "ask please");
const other = session("fake:b", "ask please", { workspaceId: "ws-other" });
const inputs = [
  [only, "needs you", [only, session("fake:b", "ask please")]],
  [mine, "needs you", [mine, other]],
  [session("fake:a", "ask please", { workspaceId: "ws-gone", updatedAt: null }), "finished", [mine, other]],
  [session("fake:a", "ask please", { workspaceId: "ws-gone" }), "finished", [mine, other]],
  [session("fake:a", "ask please", { updatedAt: null }), "finished", [mine, other]],
  [session("fake:a", "ask please", { workspaceId: "ws-demo", updatedAt: new Date(now - 60 * 60_000).toISOString() }), "finished", [mine, other]],
  [session("fake:a", "ask please", { updatedAt: new Date(now - 31 * 24 * 60 * 60_000).toISOString() }), "finished", [mine, other]],
  [session("fake:a", "same", { updatedAt: "not a date" }), "finished", [session("fake:b", "same")]],
  [session("fake:a", "same", { workspaceId: "gone" }), "finished", [session("fake:b", "same", { workspaceId: "gone" })]],
  [session("fake:a", "same", { workspaceId: "gone" }), "finished", []],
  [session("fake:a", "same"), "finished", [session("fake:a", "same")]],
  [session("fake:a", "same", { workspaceId: "gone" }), "", [session("fake:b", "same")]],
] as const;
export const golden: GoldenModule = { name: "notice-name", fns: { noticeText: (session: ProjectSession, verb: string, sessions: ProjectSession[], workspaces: WorkspaceInfo[], nowMs?: number) => noticeText(session, verb, sessions, workspaces, nowMs ?? now) } as unknown as Record<string, Fn>, cases: inputs.map(([session, verb, sessions]) => ["noticeText", [session, verb, sessions, workspaces]]) };
