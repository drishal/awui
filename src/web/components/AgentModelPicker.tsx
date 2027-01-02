// Who runs a prompt, as one capsule: the agent, its model and its level, on the composer's own three pickers. Every
// form that asks for all three draws this (a side chat's question, each run of a comparison), so they look and key
// like the composer. It only shows a choice and reports a change; what a change does to the rest is the form's.
import type { HarnessCapabilities } from "../../shared/protocol.js";
import { levelsFor, type RunCatalog } from "../side-pick.js";
import { HarnessMenu, type HarnessChoice } from "./HarnessMenu.js";
import { ModelPicker } from "./ModelPicker.js";
import { ThinkingPicker } from "./ThinkingPicker.js";

export function AgentModelPicker({ choices, harnessId, caps, catalog, model, thinkingLevel, groupLabel, agentLabel, menuLabel, disabled, onAgent, onModel, onLevel, onRefresh }: {
  choices: HarnessChoice[];
  harnessId: string;
  /** What the agent lets a caller choose; unknown hides the model and the level. */
  caps: HarnessCapabilities | undefined;
  /** What the agent offers here; null while it is being read. */
  catalog: RunCatalog | null;
  /** Null: the agent's own default. */
  model: string | null;
  /** "": the model's own default. */
  thinkingLevel: string;
  groupLabel: string;
  agentLabel: string;
  menuLabel: string;
  disabled: boolean;
  onAgent: (harnessId: string) => void;
  onModel: (model: string) => void;
  onLevel: (level: string) => void;
  onRefresh: () => Promise<void>;
}) {
  const models = catalog?.models ?? [];
  const levels = levelsFor(models, model ?? catalog?.defaultModel?.model ?? null, catalog?.thinkingLevels ?? []);
  return (
    <div className="composer-controls agent-model-picker" role="group" aria-label={groupLabel}>
      <div className="composer-pill">
        <HarnessMenu variant="chip" label={agentLabel} menuLabel={menuLabel} currentId={harnessId} disabled={disabled} choices={choices} onPick={onAgent} />
        {caps?.supportsModelSelection && (catalog === null || models.length > 0) ? (
          <div className="composer-pill-settings">
            <ModelPicker
              models={models}
              current={model}
              defaultModel={catalog?.defaultModel ? { ...catalog.defaultModel, thinkingLevel: null } : null}
              harnessId={harnessId}
              disabled={disabled}
              loading={catalog === null}
              onSelect={onModel}
              onRefresh={onRefresh}
              emptyLabel="Default model"
            />
            {caps.supportsThinkingLevel && levels.length > 0 ? (
              <ThinkingPicker
                levels={levels}
                current={thinkingLevel}
                sent={null}
                defaultLevel="Model default"
                inherited={model ? null : catalog?.defaultModel?.thinkingLevel}
                disabled={disabled}
                onSelect={onLevel}
              />
            ) : null}
          </div>
        ) : null}
      </div>
    </div>
  );
}
