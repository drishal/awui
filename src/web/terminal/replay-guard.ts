// Telling a reconnect's replay from live output. The server keeps the last 1 MiB of a terminal's output and sends it to
// every new subscriber as `replay` events (live output is `terminal` events), so when the event stream reconnects by itself
// the same output arrives a second time. Written to the screen it would double it, and the engine would answer the queries
// in it again (device attributes, cursor position), typing those answers into the shell. The rule: on a reconnect the screen
// starts over and every replay event of that connection (however many pieces the server sent) is drawn with the engine's
// replies thrown away. The first connection is not a reconnect: its replay holds the output from before the stream opened,
// whose queries still need their answers (a shell asks DA1 at startup). Live output is never muted.

export class ReplayGuard {
  private opened = false;
  private dropped = false;
  private muted = false;

  /** The stream is open (first time or again). True when this is a reconnect: the screen must start over now. */
  open(): boolean {
    const reconnect = this.opened && this.dropped;
    this.opened = true;
    this.dropped = false;
    this.muted = reconnect;
    return reconnect;
  }

  /** The stream broke and the browser will try again. */
  drop(): void {
    this.dropped = true;
  }

  /** Whether a `replay` event on this connection is output the screen has already had (so its answers are dropped). */
  replayMuted(): boolean {
    return this.muted;
  }
}
