import type { SessionMarkState, SessionsOverview } from "../../../src/shared/protocol.js";
import type { GoldenModule } from "./types.js";

const markSession = (overview: SessionsOverview, sessionId: string, mark: SessionMarkState): SessionsOverview => ({ ...overview, sessions: overview.sessions.map((session) => {
  if (session.id !== sessionId) return session;
  const { pinned: _p, archived: _a, settled: _s, snoozedUntil: _z, parked: _parked, ...rest } = session;
  return { ...rest, ...mark, ...(session.parked ? { parked: true } : {}) };
}) });
const orderSessions = (overview: SessionsOverview, key: string, ids: string[]): SessionsOverview => ({ ...overview, orders: { ...overview.orders, [key]: ids } });
const herdrBusy = (overview: SessionsOverview) => overview.sessions.some((session) => session.herdr?.status === "working" || session.herdr?.status === "blocked");

const overview = (sessions: Array<Record<string, unknown>>): SessionsOverview => ({ workspaces: [], sessions, errors: [], orders: {} } as unknown as SessionsOverview);
const row = (id: string, more: Record<string, unknown> = {}) => ({ id, harnessId: id.split(":")[0], title: id, pinned: true, archived: true, settled: true, snoozedUntil: 123, unread: true, inbox: true, parked: true, asking: true, ...more });
const cases: Array<[string, unknown[]]> = [
  ...[
    [overview([row("fake:a"), row("fake:b")]), "fake:a", { settled: true }],
    [overview([row("fake:a")]), "fake:a", { pinned: true }],
    [overview([row("fake:a")]), "fake:a", { archived: true }],
    [overview([row("fake:a")]), "fake:a", { snoozedUntil: 456 }],
    [overview([row("fake:a")]), "fake:a", { unread: true }],
    [overview([row("fake:a")]), "missing", { settled: true }],
    [overview([row("fake:a", { parked: false })]), "fake:a", { settled: true }],
    [overview([row("fake:a", { parked: true })]), "fake:a", { parked: false }],
    [overview([]), "missing", {}],
  ].map((args): [string, unknown[]] => ["markSession", args]),
  ...[
    [overview([row("fake:a")]), "project:one", ["fake:b", "fake:a"]],
    [{ ...overview([]), orders: { "project:one": ["fake:a"] } }, "project:one", ["fake:b"]],
    [{ ...overview([]), orders: { other: ["fake:a"] } }, "calendar:Today", []],
  ].map((args): [string, unknown[]] => ["orderSessions", args]),
  ...[
    overview([]), overview([row("fake:a")]), overview([row("fake:a", { herdr: { status: "working" } })]),
    overview([row("fake:a", { herdr: { status: "blocked" } })]), overview([row("fake:a", { herdr: { status: "idle" } })]),
    overview([row("fake:a", { herdr: null })]),
  ].map((args): [string, unknown[]] => ["herdrBusy", [args]]),
];
export const golden: GoldenModule = { name: "sessions", fns: { markSession, orderSessions, herdrBusy }, cases };
