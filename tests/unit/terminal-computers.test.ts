// The terminal panel's linked-computer list (src/web/terminal-computers.ts): which
// rows GET /api/computers may offer in "New terminal on…". The outbound grant is the
// target's grant to this computer; the inbound `grant` must never enable a terminal.
import { describe, expect, it } from "vitest";
import { computerTerminals, openRequestId } from "../../src/web/terminal-computers.js";

const grant = (level: string) => ({ level, folders: [], harnesses: [], ceiling: null, maxTasks: null, askFirst: false });
const computer = (overrides: Record<string, unknown> = {}) => ({
  id: "desk1234",
  name: "Desk",
  nickname: null,
  state: "online",
  paused: false,
  grant: grant("see_sessions"),
  outboundGrant: grant("full_control"),
  createdAt: 0,
  lastSeen: null,
  ...overrides,
});

describe("computerTerminals", () => {
  it("offers a computer that grants full control outbound even when it only sees sessions here", () => {
    expect(computerTerminals({ computers: [computer()] })).toEqual([{ id: "desk1234", name: "Desk" }]);
  });

  it("never offers a computer because of its inbound grant", () => {
    const inbound_only = computer({ grant: grant("full_control"), outboundGrant: grant("see_sessions") });
    expect(computerTerminals({ computers: [inbound_only] })).toEqual([]);
  });

  it("fails closed without an outbound grant, offline, or paused", () => {
    expect(computerTerminals({ computers: [computer({ outboundGrant: undefined })] })).toEqual([]);
    expect(computerTerminals({ computers: [computer({ state: "offline" })] })).toEqual([]);
    expect(computerTerminals({ computers: [computer({ paused: true })] })).toEqual([]);
    expect(computerTerminals({ computers: [computer({ state: "identity_changed" })] })).toEqual([]);
  });

  it("shows a nickname and ignores malformed payloads", () => {
    expect(computerTerminals({ computers: [computer({ nickname: " Studio " })] })).toEqual([{ id: "desk1234", name: "Studio" }]);
    expect(computerTerminals(undefined)).toEqual([]);
    expect(computerTerminals(null)).toEqual([]);
    expect(computerTerminals({ computers: "all" })).toEqual([]);
    expect(computerTerminals({ computers: [{ id: "", name: "Desk" }] })).toEqual([]);
  });
});

describe("openRequestId", () => {
  it("makes one id the target accepts, and a new one per open", () => {
    const first = openRequestId();
    expect(first).toMatch(/^[A-Za-z0-9._:-]{8,128}$/);
    expect(openRequestId()).not.toBe(first);
  });
});
