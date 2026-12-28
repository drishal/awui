import { mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
// @ts-expect-error: a plain .mjs script with no type declarations.
import * as compat from "../../scripts/linux-compat.mjs";

type Facts = { interpreter: string | null; runpath: string | null; glibc: string | null; nixOnly: boolean };
const { compareVersions, parseReadelf, portableEnv, portableProblem, GLIBC_FLOOR } = compat as {
  GLIBC_FLOOR: string;
  compareVersions: (a: string, b: string) => number;
  parseReadelf: (text: string) => Facts;
  portableProblem: (facts: Facts | null) => string | null;
  portableEnv: (targetDir: string, triple: string, env: NodeJS.ProcessEnv) => NodeJS.ProcessEnv;
};

/** Lines as GNU readelf 2.46 prints them. */
const elf = (loader: string, versions: string[], runpath?: string) => `
      [Requesting program interpreter: ${loader}]
 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]
${runpath ? ` 0x000000000000001d (RUNPATH)            Library runpath: [${runpath}]\n` : ""}
${versions.map((version, at) => `  0x00${at}0:   Name: GLIBC_${version}  Flags: none  Version: ${at + 2}`).join("\n")}
`;

describe("what a Linux binary needs", () => {
  it("reads the newest glibc as a number, not as text", () => {
    const facts = parseReadelf(elf("/lib64/ld-linux-x86-64.so.2", ["2.4", "2.28", "2.2.5", "2.9"]));
    expect(facts).toEqual({ interpreter: "/lib64/ld-linux-x86-64.so.2", runpath: null, glibc: "2.28", nixOnly: false });
    expect(compareVersions("2.4", "2.28")).toBe(-1);
    expect(compareVersions("2.28", "2.28")).toBe(0);
    expect(portableProblem(facts)).toBeNull();
  });

  it("refuses to call a Nix-linked binary portable, by its loader or by its library path", () => {
    const loader = parseReadelf(elf("/nix/store/abc-glibc-2.42/lib/ld-linux-x86-64.so.2", ["2.28"]));
    expect(loader.nixOnly).toBe(true);
    expect(portableProblem(loader)).toContain("/nix/store");
    expect(parseReadelf(elf("/lib64/ld-linux-x86-64.so.2", ["2.28"], "/nix/store/abc-gcc/lib")).nixOnly).toBe(true);
  });

  it("refuses one that needs a newer glibc than the floor, or that could not be read", () => {
    expect(portableProblem(parseReadelf(elf("/lib64/ld-linux-x86-64.so.2", ["2.28", "2.39"])))).toContain("glibc 2.39");
    expect(portableProblem(null)).toContain("readelf");
  });
});

describe("the portable build's environment", () => {
  const folder = mkdtempSync(path.join(tmpdir(), "awui-compat-"));
  afterEach(() => rmSync(folder, { recursive: true, force: true }));

  it("drops the dev shell's own linker and gives Zig the same glibc", () => {
    const env = portableEnv(folder, "aarch64-unknown-linux-gnu", { PATH: "/bin", CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER: "/nix/store/x/clang", ZIG: "/opt/zig/zig" });
    expect(env.CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER).toBeUndefined();
    expect(env.PATH).toBe("/bin");
    const wrapper = readFileSync(env.ZIG as string, "utf8");
    expect(wrapper).toContain(`exec '/opt/zig/zig' "$@" -Dtarget=aarch64-linux-gnu.${GLIBC_FLOOR}`);
    expect(statSync(env.ZIG as string).mode & 0o111).not.toBe(0);
  });
});
