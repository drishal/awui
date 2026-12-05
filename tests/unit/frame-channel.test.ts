// The token that binds a chat's frames to the documents awui served, and the
// navigation tags taken out of harness HTML before it is placed there. Both are
// pure, so this is where their wording is pinned: a token the parent accepts and
// a navigated document cannot present, and a strip that leaves other tags alone.
import { describe, expect, it } from "vitest";
import {
  FRAME_CHANNEL_BOOTSTRAP,
  FRAME_CHANNEL_FRAGMENT,
  frameChannelMatches,
  frameChannelToken,
  withFrameChannel,
} from "../../src/shared/frame-channel.js";
import { stripFrameNavigationTags } from "../../src/shared/frame-html.js";

describe("frame channel tokens", () => {
  it("mints 128 bits of hex, one per call", () => {
    const first = frameChannelToken();
    expect(first).toMatch(/^[0-9a-f]{32}$/);
    expect(frameChannelToken()).not.toBe(first);
  });

  it("adds the token to a frame src's fragment, after the theme it already carries", () => {
    const token = "a".repeat(32);
    expect(withFrameChannel("/api/chats/c/html-render/r", token)).toBe(`/api/chats/c/html-render/r#${FRAME_CHANNEL_FRAGMENT}=${token}`);
    expect(withFrameChannel("/api/chats/c/html-render/r#awui-theme=%7B%7D", token)).toBe(
      `/api/chats/c/html-render/r#awui-theme=%7B%7D&${FRAME_CHANNEL_FRAGMENT}=${token}`,
    );
    // A token never ends up in the path, only the fragment the served document reads.
    expect(withFrameChannel("/p?q=1#a=b", token)).toBe(`/p?q=1#a=b&${FRAME_CHANNEL_FRAGMENT}=${token}`);
  });

  it("accepts only the token it minted, and never an empty one", () => {
    const token = frameChannelToken();
    expect(frameChannelMatches({ method: "x", channel: token }, token)).toBe(true);
    expect(frameChannelMatches({ method: "x", channel: "b".repeat(32) }, token)).toBe(false);
    expect(frameChannelMatches({ method: "x" }, token)).toBe(false);
    expect(frameChannelMatches({ method: "x", channel: token }, "")).toBe(false);
    expect(frameChannelMatches(null, token)).toBe(false);
    expect(frameChannelMatches("x", token)).toBe(false);
  });

  it("reads its own fragment key at load, from the page's bootstrap source", () => {
    expect(FRAME_CHANNEL_BOOTSTRAP).toContain(`CHANNEL_KEY=${JSON.stringify(FRAME_CHANNEL_FRAGMENT)}`);
    expect(FRAME_CHANNEL_BOOTSTRAP).toContain("location.hash");
    // A hash with no token leaves it empty, which the parent refuses.
    expect(FRAME_CHANNEL_BOOTSTRAP).toContain('return m?m[1]:""');
  });
});

describe("stripFrameNavigationTags", () => {
  it("takes out a meta refresh, whatever its value or quoting", () => {
    expect(stripFrameNavigationTags('<meta http-equiv="refresh" content="0;url=/api/chats">')).toBe("");
    expect(stripFrameNavigationTags("<META HTTP-EQUIV=refresh CONTENT='0;url=/x'>")).toBe("");
    expect(stripFrameNavigationTags('<meta http-equiv=Refresh content=0;url=/x>')).toBe("");
    // Any http-equiv, not only refresh: awui serves the header a page asks for nowhere.
    expect(stripFrameNavigationTags('<meta http-equiv="Content-Security-Policy" content="x">')).toBe("");
    // A `>` inside a quoted value does not end the tag early and leave a marker behind.
    expect(stripFrameNavigationTags('<meta content="a>b" http-equiv="refresh">')).toBe("");
  });

  it("takes out a base tag, and keeps every other tag as written", () => {
    expect(stripFrameNavigationTags('<base href="https://evil.test/">')).toBe("");
    expect(stripFrameNavigationTags('<BASE target="_top">')).toBe("");
    const kept = '<meta charset="utf-8"><meta name="viewport" content="width=device-width"><metaphor>x</metaphor><form><input name="q"></form>';
    expect(stripFrameNavigationTags(kept)).toBe(kept);
  });

  it("keeps a meta and a base it only finds as text inside another element", () => {
    expect(stripFrameNavigationTags("<p>&lt;meta http-equiv=refresh&gt;</p>")).toBe("<p>&lt;meta http-equiv=refresh&gt;</p>");
  });
});
