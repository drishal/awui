// The native-subagent versus awui-delegation choice, shared by the orchestration guidance and
// every bot's per-send contract. It names the reasons for each route, rather than making every
// lookup pay a second chat's budget; keeping the words here prevents the two surfaces drifting.
export const DELEGATION_RULE =
  "Use your own subagent tool for a quick read-only lookup on your own model. " +
  "Use delegate_task when the work needs a different harness or model, its own worktree or write scope, " +
  "should count against the team's budget and review, must outlive this turn, or a person should be able to open it as a chat.";
