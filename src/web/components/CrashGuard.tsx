// What keeps one broken part from taking the page with it. React unmounts the whole tree when a render throws and
// nothing catches it, so a single odd tool result, or a dialog whose code is no longer on the server, left an empty
// window. A guard draws a card in that part's place, says what happened, and leaves the rest working.
//
// Two different faults land here and need different words:
// - A part of the page that could not be fetched. awui was rebuilt or restarted while this tab was open, so the file
//   names it knows are gone. React.lazy remembers the failure, so only a reload helps; the runs are on the server and
//   carry on.
// - A render that threw. Drawing it again can work (the data moved on), so that is offered first.
import { Component, Suspense, type ErrorInfo, type ReactNode } from "react";

/** A failed import() as Chromium, Firefox and Safari word it. */
export function isMissingChunk(message: string): boolean {
  return /dynamically imported module|importing a module script|module script failed|unable to preload css/i.test(message);
}

interface Props {
  /** What could not be drawn, as the card's subject: "This turn", "Settings". */
  what: string;
  /** Where the card sits: in the flow of what it replaces, floating (a dialog has no place of its own), or alone on the page. */
  place?: "inline" | "floating" | "page";
  /** Draw again when this changes: another chat, a turn that has settled. */
  resetKey?: unknown;
  children: ReactNode;
}

export class CrashGuard extends Component<Props, { message: string | null }> {
  override state: { message: string | null } = { message: null };

  static getDerivedStateFromError(error: unknown): { message: string } {
    return { message: (error instanceof Error ? error.message : String(error)) || "Unknown error" };
  }

  override componentDidCatch(error: unknown, info: ErrorInfo): void {
    // React logs the error itself; this names the part, which a minified stack does not.
    console.error(`awui: ${this.props.what} could not be drawn`, error, info.componentStack);
  }

  override componentDidUpdate(before: Props): void {
    if (this.state.message !== null && before.resetKey !== this.props.resetKey) this.setState({ message: null });
  }

  override render(): ReactNode {
    const { message } = this.state;
    const { what, place = "inline", children } = this.props;
    if (message === null) return children;
    const missing = isMissingChunk(message);
    return (
      <div className={`crash-card is-${place}`} role="alert">
        <div className="crash-words">
          <strong>{missing ? "awui was updated" : `${what} could not be drawn`}</strong>
          <span>{missing ? "Reload the page to use the new version. Your chats keep running." : message.slice(0, 200)}</span>
        </div>
        <div className="crash-actions">
          {missing ? null : <button type="button" className="btn btn-small" onClick={() => this.setState({ message: null })}>Try again</button>}
          <button type="button" className={`btn btn-small${missing ? " btn-primary" : ""}`} onClick={() => window.location.reload()}>Reload page</button>
        </div>
      </div>
    );
  }
}

/** Suspense for a part loaded on demand, with the guard around it: a chunk that fails to load throws where it is drawn. */
export function GuardedSuspense({ what, place = "floating", fallback, children }: { what: string; place?: Props["place"]; fallback: ReactNode; children: ReactNode }) {
  return <CrashGuard what={what} place={place}><Suspense fallback={fallback}>{children}</Suspense></CrashGuard>;
}
