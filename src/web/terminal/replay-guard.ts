// Telling a reconnect's replay from live output. The server keeps the last 1 MiB of a terminal's output and sends it to
// every new subscriber, so when the event stream reconnects by itself the same output arrives a second time. Written to
// the screen it would double it, and the engine would answer the queries in it again (device attributes, cursor position),
// typing those answers into the shell. The rule: on a reconnect the screen starts over, and the first chunk that follows
// (the replay) is drawn with the engine's replies thrown away. The first connection is not a reconnect: its replay holds
// the output from before the stream opened, whose queries still need their answers (a shell asks DA1 at startup).
// A reconnect to a terminal with nothing to replay would mute the reply to its first live chunk; the shell has not
// said anything yet then, so there is nothing to answer.

export class ReplayGuard {
  private opened = false;
  private dropped = false;
  private replayNext = false;

  /** The stream is open (first time or again). True when this is a reconnect: the screen must start over now. */
  open(): boolean {
    const reconnect = this.opened && this.dropped;
    this.opened = true;
    this.dropped = false;
    if (reconnect) this.replayNext = true;
    return reconnect;
  }

  /** The stream broke and the browser will try again. */
  drop(): void {
    this.dropped = true;
  }

  /** A chunk of output arrived. True when it is the replay that follows a reconnect. */
  chunk(): boolean {
    const replay = this.replayNext;
    this.replayNext = false;
    return replay;
  }
}
