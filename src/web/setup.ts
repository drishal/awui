// The first-run screens' pure side: which agents were found, what each row says and offers, and the one settings patch
// the answers become. components/SetupScreen.tsx draws it; awui-view's setup.rs is the same model for the native client.
import type { HarnessStatus, SetupAgent, SetupInfo, SidebarLayout, ThemeChoice } from "../shared/protocol.js";
import { setHarnessOn } from "./agent-order.js";

/** What a row's one button does, beside its switch. */
export type SetupAction = "sign-in" | "cancel" | "check" | "install";

export interface SetupRow {
  harness: HarnessStatus;
  line: string;
  /** The line asks for something: drawn in the caution ink. */
  caution: boolean;
  action: SetupAction | null;
  /** Found and able to start, so it can be switched on. */
  ready: boolean;
  /** The sign-in page, for a browser that did not open by itself, or the page that says how to install it. */
  page: string | null;
}

/** awui's own chat agent is not something a person installs, and comes with Pi. */
const asked = (h: HarnessStatus): boolean => !h.capabilities.webOnly;

function rowOf(harness: HarnessStatus, agent: SetupAgent | undefined): SetupRow {
  const row = (line: string, caution: boolean, action: SetupAction | null, page: string | null = null): SetupRow => ({ harness, line, caution, action, ready: harness.available, page });
  if (!harness.available) {
    return agent?.installed === false
      ? row("Not installed", false, agent.installPage ? "install" : null, agent.installPage ?? null)
      : row(`Didn't start: ${harness.reason ?? "it gave no reason"}`, true, "check");
  }
  const version = harness.version ?? "Ready";
  if (agent?.signIn === "waiting") return row("Finish signing in in your browser", false, "cancel", agent.signInPage ?? null);
  if (agent?.signIn === "out") return row(agent.signInFailed ? "Sign-in did not finish" : "Installed, not signed in", true, "sign-in");
  return row(agent?.signIn === "in" ? `${version} · Signed in` : version, false, null);
}

/** The agents on this computer first, in menu order, then the others awui works with. */
export function setupRows(harnesses: readonly HarnessStatus[], info: SetupInfo | null): { found: SetupRow[]; others: SetupRow[] } {
  const rows = harnesses.filter(asked).map((h) => rowOf(h, info?.agents[h.id]));
  // Until the server has said which are missing, one that cannot start is not listed as broken.
  const missing = (row: SetupRow) => !row.ready && (info === null || info.agents[row.harness.id]?.installed !== true);
  return { found: rows.filter((row) => !missing(row)), others: rows.filter(missing).map((row) => (info === null ? { ...row, line: "Looking…", caution: false, action: null } : row)) };
}

/** Switch one agent; the last one that is on and can start stays on. */
export function setupToggle(found: readonly SetupRow[], off: readonly string[], id: string, on: boolean): readonly string[] {
  return setHarnessOn(found.filter((row) => row.ready).map((row) => row.harness.id), off, id, on);
}

export interface SetupChoices {
  off: readonly string[];
  sidebarLayout: SidebarLayout;
  theme: ThemeChoice;
}

/** The answers as Settings saves them. Agents nobody was asked about keep the switch they had. */
export function setupPatch(choices: SetupChoices, harnesses: readonly HarnessStatus[]): { harnessesOff: string[]; sidebarLayout: SidebarLayout; theme: ThemeChoice } {
  const known = new Set(harnesses.map((h) => h.id as string));
  return { harnessesOff: choices.off.filter((id) => known.has(id)), sidebarLayout: choices.sidebarLayout, theme: choices.theme };
}

/** Whether a login is waiting for the person, so the page keeps asking how it went. */
export const setupWaiting = (info: SetupInfo | null): boolean => Object.values(info?.agents ?? {}).some((agent) => agent.signIn === "waiting");
