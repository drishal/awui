// Bounded send/stop glyph swap inside an existing fixed-size button. No button box or hit target morphs.
// Motion is CSS only while a real `busy` transition keeps the outgoing glyph alive through useLeave.
import { useRef } from "react";
import type { CSSProperties } from "react";
import { IconArrowUp, IconStop } from "../icons.js";
import { useLeave } from "../hooks.js";

export function SendStateGlyph({ busy, size = 16 }: { busy: boolean; size?: number }) {
  const { render, leaving } = useLeave(busy);
  return <span className="send-state-glyph">
    {render && leaving ? <span className="send-state-outgoing" aria-hidden="true"><IconArrowUp size={size} /></span> : null}
    <span className={busy ? "send-state-current is-stop" : "send-state-current"}>{busy ? <IconStop size={size} /> : <IconArrowUp size={size} />}</span>
  </span>;
}
