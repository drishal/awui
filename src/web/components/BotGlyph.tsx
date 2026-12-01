// A bot-tagged thread's mark, in the session row's leading column and in the chat header. It is also the
// way back to Team: a button that shows the bot's own accent token as a small square (its harness's mark
// when the profile states no accent), names itself "Bot: <name>", and opens Team on that bot's card.
// Pure drawing: the caller decides what opening it does.
import type { CSSProperties } from "react";
import { harnessColor } from "../harness-colors.js";
import type { TaggedBot } from "../team.js";
import { HarnessMark } from "./HarnessMark.js";

export function BotGlyph({
  bot,
  harnessId,
  onOpen,
  size = 8,
  className,
}: {
  bot: TaggedBot;
  /** The bot's harness, whose mark stands in when the profile states no accent. */
  harnessId: string | null;
  onOpen: () => void;
  size?: number;
  /** Placement for the region drawing it (the row's leading column needs one). */
  className?: string;
}) {
  const accent = bot.accent ? ({ "--bot-accent": `var(--${bot.accent}, var(--accent))` } as CSSProperties) : null;
  return (
    <button
      type="button"
      className={`bot-glyph${accent ? " is-accent" : ""}${className ? ` ${className}` : ""}`}
      style={accent ?? harnessColor(harnessId ?? undefined)}
      aria-label={`Bot: ${bot.name}`}
      title={`Bot: ${bot.name} · open Team`}
      onClick={(e) => {
        // The row's own press handlers (warm it, open it) are not this control's business.
        e.stopPropagation();
        onOpen();
      }}
    >
      {/* A bot with no accent wears its harness's mark; the accent square is the whole glyph otherwise. */}
      {bot.accent ? null : <HarnessMark harness={harnessId ?? undefined} size={size} />}
    </button>
  );
}
