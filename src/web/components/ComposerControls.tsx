// Model, thinking, and permission mode live inside the composer card's bottom
// row (DeepSeek Harness). Tools are never narrowed: each harness keeps its
// normal tool set.
import { useRef, useState } from "react";
import { AgentPicker } from "./AgentPicker.js";
import type { ChatState } from "../chat-state.js";
import type { ConfigPatch, HarnessStatus } from "../../shared/protocol.js";
import { configSummary, modelSummary } from "../config-summary.js";
import { handoffChoice } from "../handoff.js";
import { handoffSource } from "../../shared/handoff.js";
import { useMediaQuery } from "../hooks.js";
import { harnessColor } from "../harness-colors.js";
import { IconChevronDown } from "../icons.js";
import { ConfigSheet } from "./ConfigSheet.js";
import { HandoffDialog, type RunHandoff } from "./HandoffDialog.js";
import { HarnessMenu } from "./HarnessMenu.js";
import { HarnessMark } from "./HarnessMark.js";
import { ModelPicker } from "./ModelPicker.js";
import { PermissionPicker } from "./PermissionPicker.js";
import { ThinkingPicker } from "./ThinkingPicker.js";


/**
 * The composer's harness chip: the chat's harness, and a menu of the others to
 * hand it off to. Picking one opens the handoff dialog (how it continues, which
 * model); nothing happens to the chat until "Hand off" there. One request runs at
 * a time, and success navigates away.
 */
function HandoffChip({ chat, harnesses, draft, onHandoff, onError }: { chat: ChatState; harnesses: HarnessStatus[]; draft: string; onHandoff: RunHandoff; onError: (error: unknown) => void }) {
  const [target, setTarget] = useState<HarnessStatus | null>(null);
  const [pending, setPending] = useState(false);
  const choices = harnesses.filter((h) => h.id !== chat.harnessId).map(handoffChoice);
  const current = harnesses.find((h) => h.id === chat.harnessId);
  const running = chat.status === "running" || chat.status === "compacting" || chat.status === "stopping";
  return (
    <>
      <HarnessMenu
        variant="chip"
        label="Hand off to another harness"
        handoff
        menuLabel="Hand off to"
        currentId={chat.harnessId}
        choices={current ? [{ harness: current, blocked: "This chat's harness" }, ...choices] : choices}
        triggerText={pending ? "Handing off…" : undefined}
        hint={`Hand this chat off from ${current?.displayName ?? chat.harnessId}; it starts a fresh native session without a second writer.`}
        disabled={pending || chat.status === "disposed" || choices.every((c) => c.blocked !== null)}
        onPick={(id) => {
          if (id === chat.harnessId) return;
          setTarget(harnesses.find((h) => h.id === id) ?? null);
        }}
      />
      {target ? (
        <HandoffDialog
          target={target}
          source={handoffSource(chat, harnesses)}
          harnesses={harnesses}
          workspaceId={chat.workspace.id}
          running={running}
          draft={draft}
          run={onHandoff}
          onBusy={setPending}
          onDetachedError={onError}
          onClose={() => setTarget(null)}
        />
      ) : null}
    </>
  );
}

/** The harness's own first-listed permission mode is the safe default: it needs one shield, not a word.
 *  Any other mode stops part of the asking and keeps its label (and its warn wash). */
function quietPolicy(config: ChatState["config"]): boolean {
  const first = config.permissionModes?.[0]?.id;
  return config.permissionMode === null || config.permissionMode === first;
}

export function ComposerControls({
  chat,
  harnesses,
  onConfig,
  onConfigError,
  onRefreshModels,
  draft,
  onHandoff,
  onDefaultChat,
}: {
  chat: ChatState;
  harnesses: HarnessStatus[];
  onConfig: (patch: ConfigPatch) => Promise<void>;
  onConfigError: (error: unknown) => void;
  onRefreshModels: () => Promise<void>;
  /** The composer's text: a handoff carries it as the new chat's first request. */
  draft: string;
  onHandoff: RunHandoff;
  onDefaultChat?: (quiet?: boolean) => Promise<void>;
}) {
  const caps = chat.capabilities;
  const change = (patch: ConfigPatch) => { void onConfig(patch).catch(onConfigError); };
  const idle = chat.status === "idle" || chat.status === "error";
  const { config } = chat;
  const [settings, setSettings] = useState(false);
  /** The chip that opens the settings sheet: on a phone the sheet grows out of this box. */
  const chip = useRef<HTMLButtonElement>(null);
  const phone = useMediaQuery("(max-width: 600px)");
  const current = harnesses.find((h) => h.id === chat.harnessId);
  // A resumed chat's harness is still coming up: its pickers fade in and out until its own models arrive.
  const loading = chat.status === "starting";

  const agents = caps.supportsAgentSelection && config.agent !== undefined && config.agents !== undefined ? config.agents : null;
  return (
    <div className="composer-controls" data-harness-accent={current?.accent}>
      <div className={`composer-pickers${loading ? " is-loading" : ""}`} aria-busy={loading || undefined}>
        {agents ? <AgentPicker agents={agents} current={config.agent ?? null} disabled={!idle} onSelect={(agent) => change({ agent })} onDefault={onDefaultChat} /> : null}
        {/* One split pill: the harness mark leads, and model and level read together as a single
            sentence ("Fake Echo · Low"). Each piece is still its own menu. */}
        <div className="composer-pill">
          <HandoffChip chat={chat} harnesses={harnesses} draft={draft} onHandoff={onHandoff} onError={onConfigError} />
          {caps.supportsModelSelection || (caps.supportsThinkingLevel && config.thinkingLevels.length > 0) ? (
            <div className="composer-pill-settings">
              {caps.supportsModelSelection ? (
                <ModelPicker
                  models={config.models}
                  current={config.model}
                  harnessId={chat.harnessId}
                  disabled={!idle}
                  loading={loading && config.model === null}
                  onSelect={(model) => change({ model })}
                  onRefresh={onRefreshModels}
                />
              ) : null}
              {caps.supportsThinkingLevel && config.thinkingLevels.length > 0 ? (
                <ThinkingPicker
                  levels={config.thinkingLevels}
                  current={config.thinkingLevel}
                  sent={config.thinkingSent ?? null}
                  defaultLevel={caps.supportsThinkingDefault ? "Default" : undefined}
                  disabled={!idle}
                  onSelect={(thinkingLevel) => change({ thinkingLevel })}
                />
              ) : null}
            </div>
          ) : null}
        </div>
        {caps.supportsPermissionMode && config.permissionModes?.length ? (
          // The harness's default mode is one shield; a mode that stops asking keeps its word.
          <div className={`composer-policy${quietPolicy(config) ? " is-quiet" : ""}`}>
            <PermissionPicker
              modes={config.permissionModes}
              current={config.permissionMode ?? null}
              disabled={chat.status === "disposed"}
              onSelect={(permissionMode) => change({ permissionMode })}
            />
          </div>
        ) : null}
      </div>
      <button
        ref={chip}
        type="button"
        className="pill-trigger composer-config-chip"
        aria-haspopup="dialog"
        aria-expanded={settings}
        title="Chat settings"
        data-testid="config-chip"
        onClick={() => setSettings(true)}
      >
        <span className="harness-dot" style={harnessColor(chat.harnessId)}><HarnessMark harness={current} /></span>
        <span className="config-summary">{phone ? modelSummary(chat) : configSummary(chat, harnesses)}</span>
        <IconChevronDown size={12} />
      </button>
      {settings ? (
        <ConfigSheet
          morphFrom={chip}
          chat={chat}
          harnesses={harnesses}
          onConfig={onConfig}
          draft={draft}
          onHandoff={onHandoff}
          onHandoffError={onConfigError}
          onDefaultChat={onDefaultChat ? () => onDefaultChat(true) : undefined}
          onRefreshModels={onRefreshModels}
          onClose={() => setSettings(false)}
        />
      ) : null}
    </div>
  );
}
