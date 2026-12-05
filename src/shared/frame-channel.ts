// The opaque-origin frames a chat shows (an interaction form, an agent's
// rendered page) post their results to the app. A frame's WindowProxy survives a
// navigation of that frame, and every sandboxed document has the "null" origin,
// so neither says the message came from the document awui served. Each mounted
// frame therefore gets a random token in its URL fragment, which the document's
// own bootstrap — the only script awui trusts it with — reads once and repeats in
// every message. A document that navigated away has a new URL without the
// fragment, so it cannot know the token. Pure, so the server, the web client, and
// tests build and read the same fragment key.

/** URL fragment key carrying a frame's channel token. */
export const FRAME_CHANNEL_FRAGMENT = "awui-channel";

/** A fresh 128-bit channel token as hex; one per mounted frame. */
export function frameChannelToken(): string {
  const bytes = new Uint8Array(16);
  globalThis.crypto.getRandomValues(bytes);
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

/** A frame `src` with its channel token added to the URL's fragment. */
export function withFrameChannel(src: string, channel: string): string {
  const at = src.indexOf("#");
  const path = at === -1 ? src : src.slice(0, at);
  const fragment = at === -1 ? "" : src.slice(at + 1);
  return `${path}#${fragment === "" ? "" : `${fragment}&`}${FRAME_CHANNEL_FRAGMENT}=${channel}`;
}

/**
 * The bootstrap's read of its frame's token: the fragment, read once at load
 * before any later navigation replaces the URL. `CHANNEL` is "" for a frame
 * opened without one, and the parent never accepts that.
 */
export const FRAME_CHANNEL_BOOTSTRAP =
  `var CHANNEL_KEY=${JSON.stringify(FRAME_CHANNEL_FRAGMENT)};` +
  `var CHANNEL=(function(){try{var m=new RegExp("[#&]"+CHANNEL_KEY+"=([0-9a-f]{32})").exec(location.hash);return m?m[1]:"";}catch(e){return "";}})();`;

/**
 * Whether a window message carries the channel of the frame it claims to come
 * from. The source and opaque-origin checks stay beside it; this one is what a
 * document that navigated the frame cannot pass.
 */
export function frameChannelMatches(data: unknown, channel: string): boolean {
  if (channel === "") return false;
  if (typeof data !== "object" || data === null) return false;
  return (data as Record<string, unknown>).channel === channel;
}
