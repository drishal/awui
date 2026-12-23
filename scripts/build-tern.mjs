// The Tern client as one file, dist/tern/awui-tern.mjs: what the native awui-serve embeds, so `awui tern` needs
// no checkout and no node_modules, only a JavaScript runtime (Bun, or Node 22.19 or later) on the PATH.
// Solid's reactive build is chosen here, at bundling time (the `browser` condition), so the file runs without
// `--conditions=browser`. Part of `npm run build` and `npm run build:binary`; crates/awui-cli/build.rs reads the result.
import path from "node:path";
import { build } from "vite";

const root = path.resolve(import.meta.dirname, "..");

await build({
  root,
  configFile: false,
  publicDir: false,
  logLevel: "warn",
  // main.ts runs itself when it is the program, which Node only says from 24.2 on: bundle.ts calls it instead.
  define: { "import.meta.main": "false" },
  ssr: { noExternal: true, target: "node", resolve: { conditions: ["browser", "module", "import", "default"] } },
  build: {
    ssr: path.join(root, "vendor/tern/bundle.ts"),
    outDir: path.join(root, "dist/tern"),
    emptyOutDir: true,
    target: "node22",
    minify: true,
    rollupOptions: { output: { entryFileNames: "awui-tern.mjs", codeSplitting: false } },
  },
});
