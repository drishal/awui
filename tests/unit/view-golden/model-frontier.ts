import * as frontier from "../../../src/shared/model-frontier.js";
import type { ModelScore } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const score = (key: string, score: number, price: number, name = key): ModelScore => ({ key, name, score, price });
const model = (key: string, id = key.split("/").slice(1).join("/")) => ({ key, id });
const box = { width: 424, height: 156, left: 28, right: 10, top: 20, bottom: 24 };

const SCORES = [
  score("claude-opus-5-6", 65, 8, "Claude Opus 5.6"),
  score("claude-sonnet-5-6", 59, 4, "Claude Sonnet 5.6"),
  score("gpt-6-1-terra", 47, 2, "GPT-6.1 Terra"),
  score("glm-5-4", 43, 1.35, "GLM-5.4"),
  score("glm-5-3-flash", 24, 0.137, "GLM-5.3 Flash"),
  score("kimi-k3-2-flash", 38, 0.1, "Kimi K3.2 Flash"),
];
const MODELS = [
  model("anthropic/claude-opus-5-6-20261101"),
  model("bedrock/us.anthropic.claude-opus-5-6-v1:0"),
  model("opus", "claude-opus-5.6[1m]"),
  model("openai/gpt-6.1-terra"),
  model("litellm/z-ai/GLM-5.4"),
  model("opencode-go/glm-5.4-fast"),
  model("opencode-go/glm-5.3-flash"),
  model("opencode-go/kimi-k3.2-flash"),
  model("litellm/coder"),
];

const CATALOGUE = {
  a: {
    models: {
      "claude-opus-5-6": { name: "Claude Opus 5.6", int: 65, cost: { input: 4, output: 20 } },
      "glm-5.4": { name: "GLM-5.4", int: 43, cost: { input: 0.8, output: 3 } },
      free: { name: "Free", int: 40, cost: { input: 0, output: 0 } },
      unscored: { name: "Unscored", cost: { input: 1, output: 2 } },
      silly: { name: "Silly", int: 900, cost: { input: 1, output: 2 } },
      "bad key!": { name: "Bad", int: 10, cost: { input: 1, output: 2 } },
    },
  },
  b: {
    models: {
      "anthropic/claude-opus-5.6": { name: "Anthropic: Claude Opus 5.6", int: 65, cost: { input: 4, output: 20 } },
      "z-ai/glm-5.4": { name: "Z.ai\u0007 GLM-5.4 ", int: 43, cost: { input: 1, output: 3 } },
    },
  },
  c: { models: { "claude-opus-5-6-20261101": { name: "Claude Opus 5.6", int: 65, cost: { input: 5, output: 25 } }, "glm-5.4": { int: 43, cost: { input: 1, output: 3 } } } },
  d: "not a provider",
  e: { models: [] },
};

const drawn = frontier.modelFrontier(MODELS, SCORES).points;
const crowd = Array.from({ length: 30 }, (_, i) => ({ ...score(`m-${i}`, 10 + ((i * 7) % 50), 0.05 * (i + 1), `Model ${i}`), models: [`p/m-${i}`], frontier: i % 9 === 0 }));
const alone = [{ ...score("one", 50, 3, "One"), models: ["p/one"], frontier: true }];
const dots = frontier.frontierChart(drawn, box).dots;

export const golden: GoldenModule = {
  name: "model-frontier",
  fns: frontier as unknown as Record<string, Fn>,
  cases: [
    ...["claude-opus-5-6", "anthropic/claude-opus-5.6", "us.anthropic.claude-opus-5-6-v1:0", "claude-haiku-4-5@20251001", "opus[1m]", "openai/gpt-6-2026-10-01", "DeepSeek-V4.1-Flash-1214", "deepseek-v4", "Qwen4-35B-A3B", "glm-5.4-fast", "gemini-latest", "Model Name (beta)", ""].map(
      (id): [string, unknown[]] => ["modelScoreKey", [id]],
    ),
    ["catalogueScores", [CATALOGUE]],
    ["catalogueScores", [null]],
    ["catalogueScores", [[1, 2]]],
    ["modelFrontier", [MODELS, SCORES]],
    ["modelFrontier", [MODELS, []]],
    ["modelFrontier", [[], SCORES]],
    ...[0.05, 0.137, 0.5, 1, 1.35, 8, 10, 24.6].map((price): [string, unknown[]] => ["priceWords", [price]]),
    ["scoreWords", [score("x", 43.5, 1.35)]],
    ["frontierChart", [drawn, box]],
    ["frontierChart", [drawn, { ...box, width: 260 }]],
    ["frontierChart", [crowd, box]],
    ["frontierChart", [alone, box]],
    ["frontierChart", [[], box]],
    ["nearestDot", [dots, dots[1]!.x + 4, dots[1]!.y - 3, 22]],
    ["nearestDot", [dots, 0, 0, 22]],
  ],
};
