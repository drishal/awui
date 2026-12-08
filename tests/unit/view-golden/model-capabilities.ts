import { capabilityLines } from "../../../src/web/model-capabilities.js";
import type { ModelInfo } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";
const model = (over: Partial<ModelInfo> = {}): ModelInfo => ({ key: "fake/echo", provider: "fake", id: "echo", name: "Fake Echo", ...over });
const inputs = [
  model({ reasoning: true, vision: true, levels: ["low", "xhigh"] }), model({ reasoning: true }), model({ vision: true }), model(),
  model({ levels: [] }), model({ reasoning: false, vision: false, levels: ["low", "high"] }),
  model({ levels: ["off", "low", "high", "xhigh", "max"] }), model({ levels: ["λ"] }),
  model({ reasoning: true, vision: true, levels: ["low", "high"] }), model({ reasoning: false, vision: true }),
];
export const golden: GoldenModule = { name: "model-capabilities", fns: { capabilityLines } as unknown as Record<string, Fn>, cases: inputs.map(input => ["capabilityLines", [input]]) };
