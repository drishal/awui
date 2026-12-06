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
    # Only the wrapped clang goes on PATH: `${pkgs.libclang}` is clang-unwrapped and ships a
    # `bin/clang` that knows no glibc headers, so cc-rs picked it up by name and
    # wayland-backend's C shim failed on `stdio.h`. `pkgs.clang` is the cc-wrapper.
    pkgs.clang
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

  # Every C compile in the two spikes (wayland-backend's log shim, fontconfig, freetype, xkbcommon)
  # must run through the cc-wrapper, which is what supplies the glibc headers. Pin it instead of
  # resolving `clang` from PATH, so no unwrapped compiler can win.
  env.CC = "${pkgs.clang}/bin/clang";
  # bindgen reads libclang directly and never sees the wrapper's flags, so it gets the glibc
  # headers and clang's own resource dir by hand. Neither spike lockfile has a bindgen user today;
  # this is here so an added one does not fail the same way.
  env.BINDGEN_EXTRA_CLANG_ARGS = "-isystem ${pkgs.glibc.dev}/include -isystem ${pkgs.clang}/resource-root/include";
  # libclang for a bindgen user; winit dlopens these libraries at run time.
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
