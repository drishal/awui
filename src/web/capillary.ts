// Independent capillary-channel and native progress-fill controls. The global
// Appearance preference owns this local-only presentation; reduced-motion sets
// the motion to still even if Fluid/Liquid is selected. No Prism code, WebGL
// assets, runtime dependencies, or separate model/provider metric.
import { load, save } from "./storage.js";

/** The liquid switch is a browser-local setting, never a new config.yml field or model call. */
export function fluidEffectsOn(): boolean {
  return load<boolean>("liquidEffects", load<boolean>("capacity.liquid", true));
}

/** Startup and subsequent preference writes keep the document's one CSS reading synchronized. */
export function applyFluidEffects(on: boolean): void {
  document.documentElement.toggleAttribute("data-fluid-effects", on);
}

/** Both SVG gauges and the capacity meter update immediately after the Appearance row changes. */
export function setFluidEffects(on: boolean): void {
  save("liquidEffects", on);
  applyFluidEffects(on);
  window.dispatchEvent(new CustomEvent("awui:fluid-effects", { detail: on }));
}

export function capillaryMotionEnabled(preference: "ambient" | "simple", reducedMotion: boolean, hidden: boolean): boolean {
  return preference === "ambient" && !reducedMotion && !hidden;
}

export function capillaryAmp(depth: number): number {
  return Math.min(1.1, 0.12 + Math.sqrt(Math.max(0, depth)) * 0.45);
}

/** Analytic small high-frequency details, not an external shader or downloaded visual effect. */
export function capillaryWave(x: number, ticks: number): number {
  return Math.sin(x / 68 + ticks / 8) * 0.65 + Math.sin(x / 113 - ticks / 19) * 0.35;
}
