import type { AgentStatusState } from "../../../src/shared/protocol.js";
import * as agentStatus from "../../../src/web/agent-status.js";
import { type Fn, type GoldenModule } from "./types.js";

const states: AgentStatusState[] = ["working", "blocked", "review", "done"];

export const golden: GoldenModule = {
  name: "agent-status",
  fns: agentStatus as unknown as Record<string, Fn>,
  cases: [
    ...states.flatMap((state): Array<[string, unknown[]]> => [
      ["agentStatusText", [{ state, comment: "", at: 1 }]],
      ["agentStatusText", [{ state, comment: state === "blocked" ? "waiting on CI" : "checking the result", at: 1 }]],
    ]),
  ],
};
