// Embedded-asset registration for the legacy Node server. The native awui-serve
// bakes the web bundle, harness extensions, and orchestration skills into its
// own build (crates/awui-serve/build.rs); this checked-in empty map keeps the
// source server's import side effect valid and is never generated any more.
import { registerEmbeddedAssets } from "./embedded.js";
registerEmbeddedAssets(new Map(), new Map(), new Map());
