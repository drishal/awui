// The Team listing in Tern (the web Team view's bots and their threads, read-only): the browser's
// grouping (web/team.ts) and the terminal clients' rows (atui/team.ts) laid out as Tern nodes. A bot
// is one row with what its harness reports — mark, model, capability words, spend — and its threads
// are the rows under it. Enter on a bot folds its threads, Enter on a thread opens that chat; Tern
// draws it, and app.ts keeps the cursor, the folds, and the reads. No editing, creating, or rooms.
import { span, ui, type IconName, type Node } from "@stencil-hq/tern";
import { TEAM_EMPTY_WORDS, type TeamModel } from "../web/team.js";
import { isBusy } from "../web/session-groups.js";
import { ago } from "../web/turns.js";
import { botFacts, teamCounts, teamRows, threadFacts, threadName, type TeamRow } from "../atui/team.js";

/** How many rows the list draws before it says how many are left; a bot's threads can be long. */
export const TEAM_ROWS = 16;

export interface TeamCx {
  model: TeamModel;
  folded: ReadonlySet<string>;
  /** The row the cursor is on, as an index in `teamRows(model, folded)`. */
  at: number;
  /** The bots are being read (the first answer has not come). */
  reading: boolean;
  /** The read failed: the list says so rather than reading as an empty team. */
  error: string | null;
  on: {
    close: () => void;
    select: (at: number) => void;
    /** Enter on a row: a bot folds its threads, a thread opens its chat. */
    activate: (row: TeamRow) => void;
  };
}

/** One bot row: its fold, name, and role on the label, and its harness, model, capability, and spend under it. */
function botItem(bot: TeamRow & { kind: "bot" }, i: number, cx: TeamCx): Node {
  const profile = bot.bot;
  const threads = `${profile.threads.length} ${profile.threads.length === 1 ? "thread" : "threads"}`;
  return ui.item({
    key: `r${i}`,
    label: [span(`${cx.folded.has(bot.key) ? "▸" : "▾"} `, "muted"), span(profile.name), ...(profile.role ? [span(` · ${profile.role}`, "muted")] : [])],
    detail: botFacts(profile),
    value: profile.deleted ? "deleted" : threads,
    icon: "agents" as IconName,
  });
}

/** One thread row: the person's title, the harness and model it runs with, and its state or age. */
function threadItem(row: TeamRow & { kind: "thread" }, i: number): Node {
  const s = row.thread.session;
  const state = s.asking ? "needs you" : isBusy(s.status) ? "working" : s.updatedAt ? ago(new Date(s.updatedAt).getTime()) : "";
  return ui.item({
    key: `r${i}`,
    label: `└ ${threadName(row.thread)}`,
    detail: threadFacts(row.thread),
    value: state,
    icon: "session" as IconName,
    ...(s.asking ? { dot: "warning" } : isBusy(s.status) ? { dot: "accent" } : {}),
  });
}

const rowItem = (row: TeamRow, i: number, cx: TeamCx): Node => (row.kind === "bot" ? botItem(row, i, cx) : threadItem(row, i));

/**
 * The Team sheet: its head carries the counts, a bot and its threads are rows of one list, and the
 * foot says the keys. An empty team says what bots are (or why the read failed), never a blank sheet.
 */
export function teamNode(cx: TeamCx): Node {
  const rows = teamRows(cx.model, cx.folded);
  const shown = rows.slice(0, TEAM_ROWS);
  // A fold can shorten the list under the cursor: the sheet reads the row that exists, never a gap.
  const index = rows.length === 0 ? 0 : Math.min(cx.at, rows.length - 1);
  const at = rows[index];
  const empty = cx.error ?? (cx.reading && cx.model.bots.length === 0 ? "Reading the team…" : TEAM_EMPTY_WORDS);
  const selected = at ? `layer.team.l.r${index}` : undefined;
  const rowIndex = (id: unknown) => Number(/\.r(\d+)$/.exec(String(id))?.[1] ?? -1);
  return ui.overlay(
    {
      key: "team",
      anchor: "center",
      size: "lg",
      head: "Team",
      meta: [span(teamCounts(cx.model), "muted")],
      end: ui.button({ key: "close", text: "Close", keys: ["esc"], variant: "quiet", size: "sm", onClick: cx.on.close }),
      foot: ui.text({ key: "keys" }, [
        span("↑/↓ row · Enter opens a thread or folds a bot · ←/→ fold · r rereads · Esc closes", "muted"),
        ...(at ? [span(`  ·  ${at.kind === "bot" ? at.bot.name : threadName(at.thread)}`, "dim")] : []),
      ]),
    },
    ui.col(
      { key: "body", gap: "sm" },
      rows.length > 0
        ? ui.list(
            {
              key: "l",
              selected,
              max: { lines: TEAM_ROWS },
              onSelect: (e) => {
                const n = rowIndex(e.item);
                if (n >= 0) cx.on.select(n);
              },
              onActivate: (e) => {
                const row = rows[rowIndex(e.item)];
                if (row) cx.on.activate(row);
              },
            },
            shown.map((row, i) => rowItem(row, i, cx)),
          )
        : ui.text({ key: "empty" }, span(empty, cx.error ? "warning" : "muted")),
      rows.length > TEAM_ROWS ? ui.text({ key: "more" }, span(`${rows.length - TEAM_ROWS} more rows`, "muted")) : null,
    ),
  );
}
