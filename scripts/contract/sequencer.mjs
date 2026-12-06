// The coverage meter reads the case log after every other file has run, so the
// default "longest test first" order cannot be used. This sequencer only sorts
// by path; everything still runs in one fork (see vitest.contract.config.ts).
import { BaseSequencer } from "vitest/node";

const nameOf = (file) => file?.moduleId ?? file?.filepath ?? file?.file?.filepath ?? String(file);

export default class ContractSequencer extends BaseSequencer {
  sort(files) {
    return files.sort((a, b) => nameOf(a).localeCompare(nameOf(b)));
  }
}
