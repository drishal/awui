// The one local Appearance → Motion preference, as a document attribute the stylesheets read. The
// decoration (the shared fluid edge and wash, the ring's meniscus, the effort slider's wash) belongs to
// fluid-progress.css; reduced motion stills it even when Liquid is selected. No Prism code, WebGL assets,
// runtime dependencies, or separate model/provider metric.
import { load, save } from "./storage.js";

/** The liquid switch is a browser-local setting, never a new config.yml field or model call. */
export function fluidEffectsOn(): boolean {
  return load<boolean>("liquidEffects", load<boolean>("capacity.liquid", true));
}

/** Startup and subsequent preference writes keep the document's one CSS reading synchronized. */
export function applyFluidEffects(on: boolean): void {
  document.documentElement.toggleAttribute("data-fluid-effects", on);
}

/** Every fluid fill and the ring's meniscus update immediately after the Appearance row changes: they read
 *  the attribute, so there is nothing else to notify. */
export function setFluidEffects(on: boolean): void {
  save("liquidEffects", on);
  applyFluidEffects(on);
}
