// The sheet that starts a side chat: the question, and who answers it. The question may be about one
// turn (Ask about this turn) or the whole chat (New side chat); either goes to a side chat of the
// server's own making, which opens beside this one, so the main conversation is never written to. The
// pickers are the composer's own and open on the parent's harness, model and level. It says what the
// picked harness can enforce, and when the chat's text goes to another one.
import { useRef, useState } from "react";
import type { HarnessStatus, ModelInfo } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import type { ChatState } from "../chat-state.js";
import { levelsFor, parentPick, sidePickBody, type SidePickBody } from "../side-pick.js";
import { Dialog } from "./Dialog.js";
import { HarnessMenu } from "./HarnessMenu.js";
import { ModelPicker } from "./ModelPicker.js";
import { ThinkingPicker } from "./ThinkingPicker.js";

interface Catalog {
  models: ModelInfo[];
  thinkingLevels: string[];
  defaultModel: { model: string; thinkingLevel: string | null } | null;
}

export function SideThreadDialog({
  turn,
  chat,
  harnesses,
  onSubmit,
  onClose,
}: {
  /** The turn it is about, or null for the conversation as it stands. */
  turn: number | null;
  chat: ChatState;
  harnesses: HarnessStatus[];
  /** Ask; throws when the server refuses, and the dialog shows why. */
  onSubmit: (question: string, pick: SidePickBody) => Promise<void>;
  onClose: () => void;
}) {
  // The parent as it was when the form opened: a change in the chat behind it must not turn an untouched form into a pick.
  const [parent] = useState(() => parentPick(chat));
  const [pick, setPick] = useState(parent);
  const [own, setOwn] = useState<Catalog>({ models: chat.config.models, thinkingLevels: chat.config.thinkingLevels, defaultModel: null });
  const [other, setOther] = useState<Catalog | null>(null);
  const [question, setQuestion] = useState("");
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // A slow harness's list must not land under the one picked after it.
  const reading = useRef(0);

  const foreign = pick.harnessId !== parent.harnessId;
  const harness = harnesses.find((h) => h.id === pick.harnessId);
  const caps = foreign ? harness?.capabilities : chat.capabilities;
  const catalog = foreign ? other : own;
  const models = catalog?.models ?? [];
  const levels = levelsFor(models, pick.model ?? catalog?.defaultModel?.model ?? null, catalog?.thinkingLevels ?? []);

  const read = async (harnessId: string, refresh = false) => {
    const seq = ++reading.current;
    try {
      const answer = await api<{ models: ModelInfo[]; thinkingLevels?: string[]; defaultModel?: Catalog["defaultModel"] }>(
        `/api/harnesses/${encodeURIComponent(harnessId)}/models?workspaceId=${encodeURIComponent(chat.workspace.id)}${refresh ? "&refresh=1" : ""}`,
      );
      if (seq !== reading.current) return;
      const next = { models: answer.models, thinkingLevels: answer.thinkingLevels ?? [], defaultModel: answer.defaultModel ?? null };
      if (harnessId === parent.harnessId) setOwn({ ...next, defaultModel: null });
      else setOther(next);
    } catch (e) {
      // The side chat can still start on the harness's own default.
      if (seq === reading.current) setError(errorText(e));
    }
  };
  const pickHarness = (harnessId: string) => {
    if (harnessId === pick.harnessId) return;
    reading.current += 1;
    setError(null);
    setOther(null);
    if (harnessId === parent.harnessId) return setPick(parent);
    setPick({ harnessId, model: null, thinkingLevel: "" });
    void read(harnessId);
  };
  const pickModel = (model: string) => {
    // A level the new model does not take would be refused when the side chat starts: back to its default.
    const takes = levelsFor(models, model, catalog?.thinkingLevels ?? []).includes(pick.thinkingLevel);
    setPick({ ...pick, model, thinkingLevel: takes ? pick.thinkingLevel : "" });
  };

  const send = async () => {
    if (sending || question.trim().length === 0) return;
    setSending(true);
    setError(null);
    try {
      await onSubmit(question.trim(), sidePickBody(parent, pick));
    } catch (e) {
      setError(errorText(e));
      setSending(false);
    }
  };
  const name = harness?.displayName ?? pick.harnessId;
  return (
    <Dialog title={turn === null ? "New side chat" : `Ask about turn ${turn}`} onClose={onClose}>
      <div className="second-opinion-form">
        <p className="muted">
          {caps?.supportsReadOnlyOpen
            ? "It reads and answers in a separate side chat. Nothing is added to this conversation."
            : `${foreign ? name : "This harness"} cannot enforce read-only. The side chat is instructed to change nothing and may ask for approvals. Nothing is added to this conversation.`}
        </p>
        <textarea
          className="input"
          aria-label={turn === null ? "Side question" : "Question about this turn"}
          rows={3}
          maxLength={2000}
          autoFocus
          placeholder={turn === null ? "Ask anything about this conversation" : "Why did it choose that approach?"}
          value={question}
          disabled={sending}
          onChange={(e) => setQuestion(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter" || e.shiftKey || e.nativeEvent.isComposing) return;
            e.preventDefault();
            void send();
          }}
        />
        <div className="composer-controls" role="group" aria-label="Who answers">
          <div className="composer-pill">
            <HarnessMenu
              variant="chip"
              label={`Agent for this side chat: ${name}`}
              menuLabel="Answered by"
              currentId={pick.harnessId}
              disabled={sending}
              choices={harnesses
                .filter((h) => h.id === parent.harnessId || h.capabilities.supportsProjectFolders)
                .map((h) => ({ harness: h, blocked: h.available || h.id === parent.harnessId ? null : (h.reason ?? "Not available") }))}
              onPick={pickHarness}
            />
            {caps?.supportsModelSelection && models.length > 0 ? (
              <div className="composer-pill-settings">
                <ModelPicker
                  models={models}
                  current={pick.model}
                  defaultModel={catalog?.defaultModel ? { ...catalog.defaultModel, thinkingLevel: null } : null}
                  harnessId={pick.harnessId}
                  disabled={sending}
                  onSelect={pickModel}
                  onRefresh={() => read(pick.harnessId, true)}
                  emptyLabel="Default model"
                />
                {caps.supportsThinkingLevel && levels.length > 0 ? (
                  <ThinkingPicker
                    levels={levels}
                    current={pick.thinkingLevel}
                    sent={null}
                    defaultLevel="Model default"
                    inherited={pick.model ? null : catalog?.defaultModel?.thinkingLevel}
                    disabled={sending}
                    onSelect={(thinkingLevel) => setPick({ ...pick, thinkingLevel })}
                  />
                ) : null}
              </div>
            ) : null}
          </div>
        </div>
        {foreign ? <p className="muted">This conversation's text goes to {name}.</p> : null}
        {error ? (
          <p className="notice notice-error" role="alert">
            {error}
          </p>
        ) : null}
        <div className="dialog-actions">
          <button type="button" className="btn btn-small" onClick={onClose}>
            Cancel
          </button>
          <button type="button" className="btn btn-small btn-primary" disabled={sending || question.trim().length === 0} onClick={() => void send()}>
            {sending ? "Asking…" : "Ask"}
          </button>
        </div>
      </div>
    </Dialog>
  );
}
