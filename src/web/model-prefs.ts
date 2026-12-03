// Each harness's model prefs (favorite, hidden, and custom models) for every model picker on the page: the bootstrap's,
// then each change this page saves. A change shows at once and is saved through PUT /api/settings (`modelPrefs`, the
// whole block for that harness), so it is the same on every device after its next load; a save the server refuses
// (a session without settings.manage) puts the last saved prefs back and says why. shared/model-prefs.ts applies them.
import { useSyncExternalStore } from "react";
import type { ModelPrefs, ServerSettings } from "../shared/protocol.js";
import { NO_MODEL_PREFS } from "../shared/model-prefs.js";
import { api, errorText } from "./api.js";

let prefs: Record<string, ModelPrefs> = {};
/** Whether this server can save them: the bootstrap carries them only where a settings folder is. */
let editable = false;
const listeners = new Set<() => void>();
const notify = () => {
  for (const listener of listeners) listener();
};

/** Every harness's prefs from the bootstrap (or a settings answer); undefined when the server has nowhere to save them. */
export function setAllModelPrefs(next: Record<string, ModelPrefs> | undefined): void {
  prefs = next ?? {};
  editable = next !== undefined;
  notify();
}

/** Whether the pickers may offer the star, Hide, and Add: the server has a settings folder to save them in. */
export function useModelPrefsEditable(): boolean {
  return useSyncExternalStore(subscribe, () => editable);
}

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
};

/** One harness's prefs, live: every picker of that harness redraws when they change. */
export function useModelPrefs(harnessId: string): ModelPrefs {
  return useSyncExternalStore(subscribe, () => prefs[harnessId] ?? NO_MODEL_PREFS);
}

/** Show `next` for the harness at once and save it; on a refusal the saved prefs come back and the reason is returned. */
export async function saveModelPrefs(harnessId: string, next: ModelPrefs): Promise<string | null> {
  const before = prefs;
  prefs = { ...prefs, [harnessId]: next };
  notify();
  try {
    const saved = await api<ServerSettings>("/api/settings", { method: "PUT", body: { modelPrefs: { harness: harnessId, ...next } } });
    if (saved.values.modelPrefs) setAllModelPrefs(saved.values.modelPrefs);
    return null;
  } catch (error) {
    prefs = before;
    notify();
    return errorText(error);
  }
}
