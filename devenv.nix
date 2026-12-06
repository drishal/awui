# The awui developer environment: node for the server/web tooling, bun for the
# binary build (`--compile`) and atui, plus the e2e browsers. Everything is the
# nixpkgs build (same glibc as this machine's runtime), which is what makes the
# compiled `awui` binary run — the upstream bun binary was built against a
# different glibc and segfaulted here.
{
  config,
  pkgs,
  lib,
  ...
}: let
  runtimeLibs = lib.optionals pkgs.stdenv.isLinux [
    pkgs.wayland
    pkgs.libxkbcommon
    pkgs.vulkan-loader
    pkgs.libGL
    pkgs.mesa
    pkgs.libx11
    pkgs.libxcb
    pkgs.libxcursor
    pkgs.libxrandr
    pkgs.libxi
    pkgs.libxext
    pkgs.libxfixes
    pkgs.libxrender
  ];
in {
  packages = [
    pkgs.nodejs_22 # the server's runtime; tooling + atui's packages resolve against it
    pkgs.bun # bundler, atui, `bun build --compile`
    pkgs.esbuild # vite/rolldown's native side under nix
    pkgs.playwright-driver # the e2e browsers; PLAYWRIGHT_BROWSERS_PATH points here
  ] ++ lib.optionals pkgs.stdenv.isLinux [
    # pkg-config must see fontconfig.pc and the other native .pc files.
    pkgs.pkg-config
    pkgs.clang
    pkgs.libclang
    pkgs.fontconfig
    pkgs.freetype
    pkgs.openssl
  ] ++ runtimeLibs;

  # The browsers Playwright drives come from nixpkgs, never `npx playwright install`.
  env.PLAYWRIGHT_BROWSERS_PATH = "${pkgs.playwright-driver.browsers}";
  env.PLAYWRIGHT_SKIP_VALIDATE_HOST_REQUIREMENTS = "true";

  # The pinned nixpkgs has rustc 1.98.1. The rust-overlay input in devenv.yaml
  # pins 1.99.1 without changing the pinned nixpkgs and its glibc.
  languages.rust = {
    enable = true;
    channel = "stable";
    version = "1.99.1";
  };

  # bindgen needs libclang; winit dlopens these libraries at run time.
  env.LIBCLANG_PATH = "${pkgs.libclang.lib}/lib";
  env.LD_LIBRARY_PATH = "${lib.makeLibraryPath runtimeLibs}:/run/opengl-driver/lib";

  # Faster local runs.
  env.NPM_CONFIG_CACHE = "${config.devenv.root}/.npm-cache";

  tasks."awui:install" = {
    description = "npm install into the project";
    exec = "npm install";
    before = ["devenv:enterShell"];
  };

  tasks."awui:build" = {
    description = "Build dist/web and dist/server";
    exec = "npm run build";
  };

  tasks."awui:binary" = {
    description = "Compile the self-contained awui binary";
    exec = "bun run scripts/build-binary.ts";
    after = ["awui:build"];
  };

  processes.webui.exec = "npm run dev";
}
