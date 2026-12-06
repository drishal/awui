// The HTTP contract suite drives a real server over real sockets. It has its
// own runner: one fork, one file at a time, and a fixed file order so the last
// file can check route coverage against the cases that have run.
import path from "node:path";
import { tmpdir } from "node:os";
import { defineConfig } from "vitest/config";
import ContractSequencer from "./scripts/contract/sequencer.mjs";

// One stable path for the main process, the worker and the coverage check.
const coverage = process.env.AWUI_CONTRACT_COVERAGE ?? path.join(tmpdir(), "awui-contract-coverage.jsonl");
process.env.AWUI_CONTRACT_COVERAGE = coverage;

export default defineConfig({
  test: {
    include: ["tests/contract/**/*.test.ts"],
    environment: "node",
    testTimeout: 30_000,
    hookTimeout: 60_000,
    pool: "forks",
    forks: { singleFork: true },
    fileParallelism: false,
    isolate: false,
    sequence: { shuffle: false, sequencer: ContractSequencer },
    globalSetup: ["scripts/contract/setup.mjs"],
    env: { AWUI_CONTRACT_COVERAGE: coverage },
  },
});
