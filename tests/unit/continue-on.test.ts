// The continue-on choices every client shares (src/shared/continue-on.ts): which linked
// computer a dialog offers, the request body the transfer route reads, and the words a
// brought-back ref reports. The outbound grant decides; the inbound one never does.
import { describe, expect, it } from "vitest";
import { broughtBackText, continueDestinations, continueRequestBody, continuedRemoteChat, CONTINUE_DESTINATION, CONTINUE_GRANT_REASON, CONTINUE_THIS_HARNESS } from "../../src/shared/continue-on.js";

const grant = (level: string) => ({ level });
const computer = (overrides: Record<string, unknown> = {}) => ({
  id: "desk1234",
  name: "Desk",
  nickname: null,
  state: "online" as const,
  paused: false,
  grant: grant("see_sessions"),
  outboundGrant: grant("full_control"),
  ...overrides,
});

describe("continueDestinations", () => {
  it("offers a computer its outbound grant allows, and names it by its nickname", () => {
    expect(continueDestinations([computer(), computer({ id: "lap9", nickname: "Lap", name: "long-hostname" })])).toEqual([
      { id: "desk1234", name: "Desk", blocked: null },
      { id: "lap9", name: "Lap", blocked: null },
    ]);
  });

  it("refuses a computer by its outbound grant, never by the inbound one", () => {
    const inbound_only = computer({ grant: grant("full_control"), outboundGrant: grant("run_agents") });
    expect(continueDestinations([inbound_only])).toEqual([{ id: "desk1234", name: "Desk", blocked: CONTINUE_GRANT_REASON }]);
    expect(continueDestinations([computer({ outboundGrant: null })])[0]?.blocked).toBe(CONTINUE_GRANT_REASON);
  });

  it("says why an offline, paused or identity-changed computer cannot take the chat", () => {
    expect(continueDestinations([computer({ state: "offline" })])[0]?.blocked).toBe("Offline");
    expect(continueDestinations([computer({ state: "paused" })])[0]?.blocked).toBe("Paused");
    expect(continueDestinations([computer({ paused: true })])[0]?.blocked).toBe("Paused");
    expect(continueDestinations([computer({ state: "identity_changed" })])[0]?.blocked).toBe("Identity changed");
  });
});

describe("continueRequestBody", () => {
  it("sends a copy whole, with the repository, and never a harness or model", () => {
    expect(continueRequestBody({ how: "copy" }, "/home/you/project")).toEqual({ how: "copy", whole: true, targetRepo: "/home/you/project" });
  });

  it("sends a summary compacted, and carries the draft as the first request", () => {
    expect(continueRequestBody({ how: "summary" }, " /repo ", "now finish it")).toEqual({ how: "summary", targetRepo: "/repo", prompt: "now finish it" });
  });

  it("carries the harness the target runs the continued session on, when one was chosen", () => {
    expect(continueRequestBody({ how: "copy" }, "/repo", undefined, "claude")).toEqual({ how: "copy", whole: true, targetRepo: "/repo", harness: "claude" });
    expect(continueRequestBody({ how: "summary" }, "/repo", "go", "pi")).toEqual({ how: "summary", targetRepo: "/repo", harness: "pi", prompt: "go" });
    expect(continueRequestBody({ how: "copy" }, "/repo", undefined, "")).toEqual({ how: "copy", whole: true, targetRepo: "/repo" });
  });

  it("a writer makes it a summary, and the writer rides along", () => {
    expect(continueRequestBody({ how: "copy", writer: { harness: "claude" } }, "/repo")).toEqual({ how: "summary", targetRepo: "/repo", writer: { harness: "claude" } });
  });
});

describe("continuedRemoteChat", () => {
  it("reads the proxy snapshot's computer and its r- id", () => {
    expect(continuedRemoteChat({ chatId: "r-desk1234-ab12", computer: { id: "desk1234" } })).toBe(true);
    expect(continuedRemoteChat({ chatId: "c-local", computer: { id: "x" } })).toBe(false);
    expect(continuedRemoteChat({ chatId: "r-desk1234-ab12" })).toBe(false);
    expect(continuedRemoteChat(null)).toBe(false);
  });
});

describe("broughtBackText", () => {
  it("names the ref, its size when known, and never claims a checkout", () => {
    expect(broughtBackText({ ref: "refs/remotes/link-desk/main", size: 2048 })).toBe("Brought back refs/remotes/link-desk/main (2,048 bytes). Your working tree and index are unchanged.");
    expect(broughtBackText({ ref: "refs/remotes/link-desk/main" })).toBe("Brought back refs/remotes/link-desk/main. Your working tree and index are unchanged.");
  });

  it("the dialog's words keep their one meaning", () => {
    expect(CONTINUE_DESTINATION).toBe("Continue on…");
    expect(CONTINUE_THIS_HARNESS).toBe("This computer");
  });
});
