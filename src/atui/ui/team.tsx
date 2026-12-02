// Team in a terminal (the web sidebar's Team view, read-only): the bots on any harness, each with
// its threads from every harness, drawn as a full-pane view like Review and the board. The grouping,
// order, capability words and spend are web/team.ts's and the rows are atui/team.ts's, so a bot reads
// the same here as in the browser; this file only draws them and maps the keys. Enter on a bot folds
// its threads, Enter on a thread opens that chat (its harness and project switch with it); the one
// thing a terminal cannot open says why — the Awui harness's chats are the web UI's surface.
import { createEffect, createMemo, createSignal, For, onMount, Show } from "solid-js";
import { useKeyboard, useTerminalDimensions } from "@opentui/solid";
import type { ProjectSession } from "../../shared/protocol.js";
import { isBusy } from "../../web/session-groups.js";
import { buildTeam, TEAM_EMPTY_WORDS, type TeamThread } from "../../web/team.js";
import { ago } from "../format.js";
import { fitHints } from "../footer.js";
import { harnessGlyph } from "../neat.js";
import { accentOf } from "../theme.js";
import { botFacts, moveTeam, openThreadReason, teamBotKey, teamCounts, teamFold, teamRows, threadFacts, threadName, toggleTeamFold, type TeamRow } from "../team.js";
import { useAtui, useTheme } from "./context.js";

/** Rows PageUp and PageDown move: about a pane's worth of thread rows. */
const PAGE = 10;

export function TeamView(p: { onClose: () => void; onOpenSession: (s: ProjectSession) => void; side?: number }) {
  const app = useAtui();
  const t = useTheme();
  const size = useTerminalDimensions();
  const [folded, setFolded] = createSignal<ReadonlySet<string>>(new Set());
  const [at, setAt] = createSignal(0);
  /** Why the row Enter stands on cannot open here (a web-only harness, one not installed). */
  const [note, setNote] = createSignal<string | null>(null);

  const model = createMemo(() => buildTeam({ bots: app.bots(), sessions: app.teamSessions(), rooms: [], harnesses: app.teamHarnesses(), routines: null }));
  const rows = createMemo(() => teamRows(model(), folded()));
  const row = (): TeamRow | undefined => rows()[at()];
  const harnessAccent = (id: string) => accentOf(t(), app.teamHarnesses().find((h) => h.id === id)?.accent);
  const width = () => Math.max(30, size().width - (p.side ?? 0) - 4);

  onMount(() => void app.refreshTeam());

  // A fold or a reread changes the list under the cursor: the cursor stays on a row that exists.
  createEffect(() => {
    const count = rows().length;
    if (count === 0) setAt(0);
    else if (at() >= count) setAt(count - 1);
  });

  const activate = (target: TeamRow | undefined) => {
    if (!target) return;
    if (target.kind === "bot") return setFolded((set) => toggleTeamFold(set, target.key));
    const reason = openThreadReason(app.teamHarnesses(), target.thread);
    if (reason) return setNote(reason);
    setNote(null);
    p.onClose();
    p.onOpenSession(target.thread.session);
  };
  /** The bot a row belongs to: the row itself, or the thread's (its header above). */
  const botOf = (target: TeamRow | undefined) => (target?.kind === "bot" ? target.bot : target?.bot);
  /** The thread Enter would open, when the cursor's row is one. */
  const thread = createMemo(() => {
    const target = row();
    return target?.kind === "thread" ? target.thread : null;
  });
  const opens = createMemo(() => {
    const target = thread();
    return target !== null && openThreadReason(app.teamHarnesses(), target) === null;
  });

  useKeyboard((key) => {
    if (key.defaultPrevented) return;
    key.preventDefault();
    if (key.name === "escape" || key.name === "q") return p.onClose();
    if (key.name === "up" || key.name === "k") return setAt((i) => moveTeam(rows(), i, -1));
    if (key.name === "down" || key.name === "j") return setAt((i) => moveTeam(rows(), i, 1));
    if (key.name === "pageup") return setAt((i) => moveTeam(rows(), i, -PAGE));
    if (key.name === "pagedown") return setAt((i) => moveTeam(rows(), i, PAGE));
    if (key.name === "home") return setAt(0);
    if (key.name === "end") return setAt(moveTeam(rows(), rows().length, 0));
    if (key.name === "r") return void app.refreshTeam();
    const target = row();
    if (key.name === "left" || key.name === "h") {
      const bot = botOf(target);
      if (bot) setFolded((set) => teamFold(set, teamBotKey(bot), false));
      return;
    }
    if (key.name === "right" || key.name === "l") {
      const bot = botOf(target);
      if (bot) setFolded((set) => teamFold(set, teamBotKey(bot), true));
      return;
    }
    if (key.name === "return") return activate(target);
  });

  /** Lines a row takes: a bot's head and its facts, or one thread line. */
  const linesOf = (item: TeamRow) => (item.kind === "bot" ? 2 : 1);
  const budget = () => Math.max(4, size().height - 8);
  /** The rows a pane draws, from the first that keeps the cursor's row in view, leaving a line for what is above and below. */
  const windowOf = () => {
    const list = rows();
    const index = Math.min(at(), Math.max(0, list.length - 1));
    if (list.length === 0) return { from: 0, to: 0 };
    let from = index;
    let used = linesOf(list[index] as TeamRow);
    while (from > 0 && used + linesOf(list[from - 1] as TeamRow) <= budget()) {
      from -= 1;
      used += linesOf(list[from] as TeamRow);
    }
    let to = index + 1;
    while (to < list.length && used + linesOf(list[to] as TeamRow) <= budget()) {
      used += linesOf(list[to] as TeamRow);
      to += 1;
    }
    return { from, to };
  };

  /** A thread's own state at the right of its line: the person it waits on, its run, else its age. */
  const threadState = (thread: TeamThread) => {
    const s = thread.session;
    if (s.asking) return { text: "needs you", fg: t().warn };
    if (isBusy(s.status)) return { text: "working", fg: t().accent };
    return { text: s.updatedAt ? ago(s.updatedAt) : "", fg: t().muted };
  };

  return (
    <box flexGrow={1} flexDirection="column" backgroundColor={app.glass() ? undefined : t().bg} paddingLeft={2} paddingRight={2}>
      <box flexDirection="row" flexShrink={0} marginTop={1}>
        <text flexGrow={1} fg={t().muted} wrapMode="none" truncate>
          <b style={{ fg: t().text }}>Team</b>
          {`   ${teamCounts(model())}`}
        </text>
        <text flexShrink={0} marginLeft={2} fg={note() ? t().warn : t().muted} wrapMode="none" truncate>
          {note() ?? fitHints(["↑↓ row", "Enter opens", "←→ folds", "r rereads", "Esc close"], Math.max(20, width() - 22))}
        </text>
      </box>
      <Show when={app.teamError()}>{(why) => <text flexShrink={0} marginTop={1} fg={t().danger} wrapMode="word">{why()}</text>}</Show>
      <Show
        when={rows().length > 0}
        fallback={
          <box flexShrink={0} marginTop={1} flexDirection="column">
            <text fg={t().muted} wrapMode="word">
              {app.bots() === null && app.teamError() === null ? "Reading the bots…" : TEAM_EMPTY_WORDS}
            </text>
          </box>
        }
      >
        <box flexDirection="column" flexGrow={1} overflow="hidden" marginTop={1}>
          <Show when={windowOf().from > 0}>
            <text flexShrink={0} fg={t().muted}>{`${windowOf().from} earlier`}</text>
          </Show>
          <For each={rows().slice(windowOf().from, windowOf().to)}>
            {(item, k) => {
              const i = () => windowOf().from + k();
              const selected = () => i() === at();
              return (
                <box flexDirection="column" flexShrink={0} marginTop={i() === 0 ? 0 : item.kind === "bot" ? 1 : 0} backgroundColor={selected() ? t().selection : undefined} onMouseDown={() => {
                  setAt(i());
                  activate(item);
                }}>
                  {item.kind === "bot" ? (
                    <>
                      <text wrapMode="none" truncate>
                        <span style={{ fg: selected() ? t().accent : t().muted }}>{`${folded().has(item.key) ? "▸" : "▾"} `}</span>
                        <span style={{ fg: harnessAccent(item.bot.harnessId ?? "") }}>{`${harnessGlyph(item.bot.harnessId ?? "")} `}</span>
                        <b style={{ fg: selected() ? t().text : t().text2 }}>{item.bot.name}</b>
                        <Show when={item.bot.role}>{(role) => <span style={{ fg: t().muted }}>{` · ${role()}`}</span>}</Show>
                        <span style={{ fg: t().muted }}>{`   ${item.bot.deleted ? "deleted" : `${item.bot.threads.length} ${item.bot.threads.length === 1 ? "thread" : "threads"}`}`}</span>
                      </text>
                      <text fg={selected() ? t().text2 : t().muted} wrapMode="none" truncate>{`    ${botFacts(item.bot)}`}</text>
                    </>
                  ) : (
                    <ThreadRow item={item} selected={selected()} state={threadState(item.thread)} harnessAccent={harnessAccent} />
                  )}
                </box>
              );
            }}
          </For>
          <Show when={windowOf().to < rows().length}>
            <text flexShrink={0} fg={t().muted}>{`${rows().length - windowOf().to} more`}</text>
          </Show>
          <Show when={opens()}>
            <text flexShrink={0} marginTop={1} fg={t().muted}>Enter opens this thread in its own harness</text>
          </Show>
        </box>
      </Show>
    </box>
  );
}

/** One thread row: harness mark, the person's title, its own state, and the harness, model, and spend it runs with. */
function ThreadRow(p: {
  item: Extract<TeamRow, { kind: "thread" }>;
  selected: boolean;
  state: { text: string; fg: string };
  harnessAccent: (harnessId: string) => string;
}) {
  const t = useTheme();
  const s = p.item.thread.session;
  return (
    <text wrapMode="none" truncate>
      <span style={{ fg: t().muted }}>{"    "}</span>
      <span style={{ fg: p.harnessAccent(s.harnessId) }}>{`${harnessGlyph(s.harnessId)} `}</span>
      <span style={{ fg: p.selected ? t().text : t().text2 }}>{threadName(p.item.thread)}</span>
      <Show when={p.state.text}>
        <span style={{ fg: p.state.fg }}>{`  ${p.state.text}`}</span>
      </Show>
      <span style={{ fg: t().muted }}>{`   ${threadFacts(p.item.thread)}`}</span>
    </text>
  );
}
