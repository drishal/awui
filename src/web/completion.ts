// Detect a checklist row that finished while on screen. Mounted completed rows
// never replay completion; an undone row clears immediately and starts cold.
export interface CompletionDraw {
  check: boolean;
  strike: boolean;
}
/** The phase stays latched so a later identical state update cannot cut its draw short. */
export function completionTransition(previous: string, next: string, alreadyDrew = false): { phase: CompletionDraw; drawn: boolean } {
  return /done|complete/.test(next) && alreadyDrew
    ? { phase: { check: true, strike: true }, drawn: true }
    : /done|complete/.test(next) && !/done|complete/.test(previous)
      ? { phase: { check: true, strike: true }, drawn: true }
      : { phase: { check: false, strike: false }, drawn: false };
}
