import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App.js";
import { installRipple } from "./ripple.js";
import { pulseBackdrop } from "./backdrop-live.js";
import { mountGuestOrApp } from "./guest-view.js";
import "./styles.css";

import { applyFluidEffects, fluidEffectsOn } from "./capillary.js";

applyFluidEffects(fluidEffectsOn());
installRipple();
// One listener for every scroller on the page: scroll does not bubble, but a capture-phase listener on the
// document hears each of them, and capture is all it needs — it reads no layout, it only drops the menus' blur
// while the list under them moves (backdrop-live.ts).
document.addEventListener("scroll", pulseBackdrop, { capture: true, passive: true });

const root = document.getElementById("root");
if (root) {
  // A guest link (/guest/:token) renders its own standalone view, outside the app shell.
  mountGuestOrApp();
}
