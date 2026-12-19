// The queue wire has no IDs. These tests state the event orders for the server-owned handoff ledger.
import { describe, expect, it } from "vitest";
import { QueueLinks } from "../../src/server/chats/queue-links.js";

const queue = (steering: string[], followUp: string[]) => ({ steering, followUp });

describe("queue source IDs", () => {
  it("creates one queue source and associates its delivered prompt once", () => {
    const links = new QueueLinks();
    const id = links.send("later", "followUp");
    links.sync(queue([], ["later"]));
    links.sync(queue([], []));
    expect(links.userMessage("later", "followUp")).toBe(id);
    expect(links.userMessage("later", "followUp")).toBeUndefined();
  });

  it("accepts the prompt after the queue left, and after an edit", () => {
    const links = new QueueLinks();
    const first = links.send("first old", "followUp");
    const second = links.send("second old", "followUp");
    links.sync(queue([], ["first old", "second old"]));
    links.sync(queue([], ["second old"]));
    links.revise(queue([], ["second new"]));
    links.sync(queue([], ["second new"]));
    links.sync(queue([], []));
    expect(links.userMessage("first old", "followUp")).toBe(first);
    links.sync(queue([], []));
    expect(links.userMessage("second new", "followUp")).toBe(second);
    expect(links.userMessage("second new", "followUp")).toBeUndefined();
  });

  it("does not pick up a same-text manual prompt or a repeat empty update", () => {
    const links = new QueueLinks();
    links.send("same words", "followUp");
    links.sync(queue([], ["same words"]));
    links.sync(queue([], []), true);
    expect(links.userMessage("same words", "followUp")).toBeUndefined();
  });

  it("accepts a steer whose message precedes its queue adjustment", () => {
    const links = new QueueLinks();
    const id = links.send("change course", "steer");
    expect(links.userMessage("change course", "steer")).toBe(id);
    links.sync(queue([], []));
    expect(links.userMessage("change course", "steer")).toBeUndefined();
  });

  it("a queue update can arrive before a steer, without cancelling that outgoing prompt", () => {
    const links = new QueueLinks();
    const id = links.send("change course", "steer");
    links.sync(queue(["change course"], []));
    expect(links.userMessage("change course", "steer")).toBe(id);
  });

  it("a normal prompt consumes a promoted follow-up, then the new follow-up is a separate ID", () => {
    const links = new QueueLinks();
    const promoted = links.send("carry on", "followUp");
    links.sync(queue([], ["carry on"]));
    expect(links.echo("carry on", "followUp")).toBe(promoted);
    expect(links.userMessage("carry on", "followUp")).toBe(promoted);
    links.sync(queue([], []));
    const second = links.send("carry on", "followUp");
    expect(second).not.toBe(promoted);
    links.sync(queue([], ["carry on"]));
    links.sync(queue([], []));
    expect(links.userMessage("carry on", "followUp")).toBe(second);
    expect(links.userMessage("carry on", "followUp")).toBeUndefined();
  });

  it("withdraws an edited row instead of animating a later unrelated echo of its old words", () => {
    const links = new QueueLinks();
    links.send("next", "followUp");
    const removed = links.send("first version", "followUp");
    links.sync(queue([], ["next", "first version"]));
    const edited = links.revise(queue([], ["first edited"]));
    expect(links.userMessage("next", "followUp")).toBeUndefined();
    links.sync(queue([], ["first edited"]));
    links.sync(queue([], []));
    const accepted = links.userMessage("first edited", "followUp");
    const second = links.send("first edited", "followUp");
    const editedAgain = links.send("first edited", "followUp");
    links.revise(queue([], ["first edited"]));
    links.sync(queue([], ["first edited"]));
    links.revise(queue([], []));
    expect(links.userMessage("first version", "followUp")).not.toBe(removed);
    expect(links.userMessage("first edited", "followUp")).not.toBe(accepted);
    expect(editedAgain).not.toBe(removed);
    expect(editedAgain).not.toBe(accepted);
    expect(links.userMessage("next", "followUp")).toBeUndefined();
  });
});
