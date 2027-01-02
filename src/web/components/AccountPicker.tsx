// Native account choice as an opaque provider/index id, never a credential or email.
// Harness adapters may offer /session pin even if their models rarely change.
import { useEffect, useState } from "react";
import type { ChatState } from "../chat-state.js";
import type { OauthAccountChoice } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { Select } from "./Select.js";

/** Whether each harness had an account to offer when last asked, so a sheet opened again has its row (or knows it has
 *  none) from its first frame. Only that: which account is current belongs to one chat. */
const offered = new Map<string, boolean>();

export function AccountPicker({ chat }: { chat: ChatState }) {
  const [choices, setChoices] = useState<OauthAccountChoice[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let mounted = true;
    if (!chat.capabilities.supportsAccountSelection) return;
    void api<{ accounts: OauthAccountChoice[] }>(`/api/chats/${chat.chatId}/accounts`).then((result) => {
      offered.set(chat.harnessId, result.accounts.some((choice) => choice.supported));
      if (mounted) setChoices(result.accounts);
    }).catch(() => mounted && setChoices([]));
    return () => { mounted = false; };
  }, [chat.capabilities.supportsAccountSelection, chat.chatId, chat.harnessId]);
  // The row is drawn (disabled) while the list is on its way: a row arriving late makes a phone's sheet jump up by its
  // height in the middle of growing out of its chip.
  const shown = choices ? choices.some((choice) => choice.supported) : offered.get(chat.harnessId) ?? true;
  if (!chat.capabilities.supportsAccountSelection || !shown) return null;
  const idle = chat.status === "idle" || chat.status === "error";
  return (
    <div className="config-row">
      <label htmlFor={`account-${chat.chatId}`} className="config-row-label">Account</label>
      <div className="config-account-picker">
        <Select
          id={`account-${chat.chatId}`}
          label="Native session account"
          placeholder="Native account…"
          disabled={!idle || busy || !choices}
          value={choices?.find((choice) => choice.current)?.id ?? ""}
          options={(choices ?? []).filter((a) => a.supported).map((a) => ({ value: a.id, label: `${a.provider} account ${a.index}` }))}
          onChange={async (id) => {
            setBusy(true); setError(null);
            try {
              await api(`/api/chats/${chat.chatId}/account`, { body: { id } });
              setChoices((current) => current?.map((choice) => ({ ...choice, current: choice.id === id })) ?? null);
            } catch (e) {
              setError(errorText(e));
            } finally { setBusy(false); }
          }}
        />

        {error ? <span className="notice-error">{error}</span> : null}
      </div>
    </div>
  );
}
