// The four starter specialists Settings → Agents and a chat can add: explorer, oracle, designer, fixer. Harness and model
// are left out on purpose, so a starter runs on the caller's own harness until the person picks one: nothing chooses a
// paid model for them. The Rust side reads the same list from crates/awui-api/src/starter_roles.json; a unit test holds the two equal.
import type { DelegationRoleSettings } from "./protocol.js";

export const STARTER_ROLES: readonly DelegationRoleSettings[] = [
  { id: "explorer", route: "Find where something lives in the code, or trace how a behaviour works, before a change is planned.", prompt: "Map the code the brief asks about. Report file:line references, the call path, and what you could not confirm.", access: "read-only", isolation: "none" },
  { id: "oracle", route: "A consequential design choice, a disputed fix, or a subtle regression needs a careful second opinion.", prompt: "Weigh the options against the code as it is. Give ranked risks, the alternatives, one recommendation, and a test that would prove it wrong.", access: "read-only", isolation: "none" },
  { id: "designer", route: "A screen, flow, or layout needs a UI and accessibility review or a design proposal.", prompt: "Review the interface the brief names: its states, spacing, contrast, keyboard reach, and motion against the project's design rules. Give concrete fixes with file:line and a checklist to verify them.", access: "read-only", isolation: "none" },
  { id: "fixer", route: "A bounded change with clear acceptance criteria is ready to implement.", prompt: "Make the change the brief describes and nothing more. Run the checks it names. Report the changed files, each command you ran with its exit status, and any risk left.", access: "write", isolation: "worktree" },
];

/** The starters whose ids are not taken yet, in their order: adding twice never duplicates or overwrites a role. */
export function missingStarters(taken: readonly string[]): DelegationRoleSettings[] {
  return STARTER_ROLES.filter((role) => !taken.includes(role.id)).map((role) => ({ ...role }));
}
