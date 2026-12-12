// The Nix modules (contrib/nixos/awui.nix, contrib/home-manager/awui-service.nix)
// parse. Nix itself is not a dependency of this repo — the maintainer's machine
// has it, most contributors' machines and CI do not — so the check runs only
// when nix-instantiate is on the PATH and skips itself otherwise. It is a parse
// check only: module options and values are judged by NixOS itself, at the
// user's rebuild. What the modules promise about secrets is checked as text at
// the end of this file: it cannot be evaluated here either, and a regression
// there is the one that publishes a key.
import { execFile } from "node:child_process";
import { readFileSync } from "node:fs";
import path from "node:path";
import { promisify } from "node:util";
import { describe, expect, it } from "vitest";

const execFileP = promisify(execFile);

async function nixOnPath(): Promise<boolean> {
  try {
    await execFileP("nix-instantiate", ["--version"], { timeout: 10_000 });
    return true;
  } catch {
    return false; // Not on this machine's PATH; the test skips itself.
  }
}

const HERE = import.meta.dirname ?? path.dirname(new URL(import.meta.url).pathname);
const MODULES = ["../../contrib/nixos/awui.nix", "../../contrib/home-manager/awui-service.nix"];

describe("the nix modules parse", () => {
  it("nix-instantiate --parse accepts both modules", async () => {
    if (!(await nixOnPath())) {
      // No nix here: nothing to check, and no failure to owe anyone.
      expect(true).toBe(true);
      return;
    }
    for (const module of MODULES) {
      const file = path.join(HERE, module);
      // --parse reads the file as an expression and never evaluates it, so the
      // check holds without a nixpkgs checkout beside it.
      await expect(execFileP("nix-instantiate", ["--parse", file], { timeout: 30_000 })).resolves.toMatchObject({ stdout: expect.any(String) });
    }
  });
});

// The modules render the link block as config.yml spells it: `link:` with
// reachable_on (tailscale, network, or an explicit host:port socket), name, and
// port, and no firewall opening unless it is asked for. A link block is
// declared only through the link submodule's options, so the user-exposed
// names here are the ones a config reads.
const LINK_WIRING = [
  'enable = mkEnableOption "linked computers',
  "reachableOn = mkOption {",
  "reachable_on = cfg.link.reachableOn;",
  "openFirewall = mkOption {",
];

describe("the nix modules declare the link block", () => {
  it("exposes link.reachable_on through the option a config reads, and opens no firewall by default", () => {
    for (const module of MODULES) {
      const text = readFileSync(path.join(HERE, module), "utf8");
      for (const snippet of LINK_WIRING) expect(text).toContain(snippet);
      // The firewall default is off in both: nothing listens until a computer is linked.
      expect(text).toMatch(/openFirewall = mkOption \{\s*\n\s*type = types\.bool;\s*\n\s*default = false;/);
    }
  });
});

// The modules render config.yml into /nix/store, so both must offer a way to give
// the unit a key from a file outside the store instead. Evaluating the modules
// needs a nixpkgs checkout and a rebuild, so this is a text check: every part the
// promise rests on has to be there.
const SECRET_WIRING = [
  "environmentFiles = mkOption {",
  "  type = types.listOf types.str;",
  "EnvironmentFile = cfg.environmentFiles;",
  'assertion = all (file: !(hasPrefix "/nix/store/" file)) cfg.environmentFiles;',
  'secretWords = [ "api_key" "token" "secret" "password" ];',
  "optional (extraConfigSecrets != [ ])",
];

describe("the nix modules keep secrets out of the store", () => {
  it("reads keys from environment files and warns on a credential in extraConfig", () => {
    for (const module of MODULES) {
      const text = readFileSync(path.join(HERE, module), "utf8");
      for (const snippet of SECRET_WIRING) expect(text).toContain(snippet);
    }
  });
});
