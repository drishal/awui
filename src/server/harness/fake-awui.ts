// A test-only stand-in for the Awui harness. The real adapter (awui.ts) drives a
// locked-down `pi` child, which is too heavy for a browser test that only needs
// the scope's start screen. This one answers from the fake adapter's scripted
// runs and declares the same containment the UI reads, so a test can tell the
// read-only surface apart from a coding harness without booting anything.
import { FakeAdapter } from "./fake.js";

export class FakeAwuiAdapter extends FakeAdapter {
  constructor() {
    super({
      id: "awui",
      displayName: "Awui",
      chunkDelayMs: Number(process.env.AWUI_FAKE_DELAY_MS ?? 5),
      // Its scripts answer in words instead of writing, as the real child's denied tools do.
      refuseWrites: true,
      capabilities: {
        readOnlyHarness: true,
        webOnly: true,
        supportsProjectFolders: false,
        supportsPermissionMode: false,
        supportsFork: false,
        supportsHandoff: false,
        supportsRewind: false,
        supportsResumeCommand: false,
      },
    });
  }
}
