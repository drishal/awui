// What a chat pane does with its chat, through the server: send (with the
// app's own /compact and /rename), stop, answer, change the model or the
// thinking level, re-read the models, and hand the chat off. The chat beside
// the main one uses these; the main pane's own versions in App.tsx do more
// (Edit and Retry by branching, forks, file undo), so it keeps them.
import type { HandoffOptions } from "../shared/handoff.js";
import { handoffRequestBody } from "../shared/handoff.js";
import { continueRequestBody } from "../shared/continue-on.js";
import type { ChatSnapshot, ConfigPatch, HandoffResult, ImageAttachment, InteractionAnswer, SendMode, SideThreadResult } from "../shared/protocol.js";
import { api, ApiError, idempotencyKey } from "./api.js";
import type { ChatState } from "./chat-state.js";
import { appCommand, sideCommand } from "./commands.js";

export interface ChatActions {
  send: (text: string, mode: SendMode, images?: ImageAttachment[], options?: { compactFirst?: boolean; attachments?: string[]; idempotencyKey?: string }) => Promise<boolean>;
  stop: () => void;
  answer: (requestId: string, answer: InteractionAnswer) => Promise<void>;
  configure: (patch: ConfigPatch) => Promise<void>;
  refreshModels: () => Promise<void>;
  /** Hand the chat off the way the dialog chose; throws what the server said, for the dialog to show. */
  handoff: (harnessId: string, draft: string, opts: HandoffOptions, key: string) => Promise<void>;
  /** Continue the chat on a linked computer and open its proxy here; throws what the server said. */
  continueOn: (computer: string, draft: string, opts: HandoffOptions, targetRepo: string, harness: string, key: string, snapshot?: ChatSnapshot) => Promise<void>;
}

export function chatActions(
  chat: ChatState,
  setChat: (update: (prev: ChatState | null) => ChatState | null) => void,
  { fail, onReplaced, onSideOpened }: { fail: (e: unknown) => void; onReplaced: (snapshot: ChatSnapshot) => void; /** A `/btw` in this pane's chat made a side chat: the pane shows it in place of what it had. */ onSideOpened?: (snapshot: ChatSnapshot) => void },
): ChatActions {
  const id = chat.chatId;
  return {
    send: async (text, mode, images = [], options = {}) => {
      // A side-chat command comes before the send mode, the images, and the attachments, so a `/btw`
      // typed while this chat runs never lands in it as a steer (B2).
      const side = sideCommand(text);
      if (side) {
        if (images.length > 0 || (options.attachments?.length ?? 0) > 0) {
          fail(new Error("Side chats take a text question only. Remove the attachment."));
          return false;
        }
        // The server refuses this too; here it is a sentence instead of a failed request.
        if (chat.side) {
          fail(new Error("Side chats cannot start inside a side chat."));
          return false;
        }
        try {
          const result = await api<SideThreadResult>(`/api/chats/${id}/side`, {
            body: side.arg ? { question: side.arg } : {},
            ...(side.arg ? { idempotencyKey: idempotencyKey() } : {}),
          });
          if (onSideOpened) onSideOpened(result.snapshot);
          else fail(new Error("The side chat opened, but this pane cannot show it."));
          return true;
        } catch (e) {
          fail(e);
          return false;
        }
      }
      const command = mode === "normal" && images.length === 0 && (options.attachments?.length ?? 0) === 0 ? appCommand(text) : null;
      try {
        if (command?.name === "compact") await api(`/api/chats/${id}/compact`, { body: command.arg ? { instructions: command.arg } : {} });
        else if (command?.name === "rename" && command.arg) await api(`/api/chats/${id}/rename`, { body: { name: command.arg } });
        else if (command) return false;
        else
          await api(`/api/chats/${id}/messages`, {
            body: {
              text,
              mode,
              ...(images.length > 0 ? { images } : {}),
              ...(options.attachments && options.attachments.length > 0 ? { attachments: options.attachments.map((a) => ({ id: a })) } : {}),
              ...(options.compactFirst ? { compactFirst: true } : {}),
            },
            ...(options.idempotencyKey ? { idempotencyKey: options.idempotencyKey } : {}),
          });
        return true;
      } catch (e) {
        fail(e);
        return false;
      }
    },
    stop: () => {
      setChat((prev) => (prev && prev.chatId === id && prev.status !== "idle" ? { ...prev, status: "stopping" } : prev));
      api(`/api/chats/${id}/abort`, { body: {} }).catch(fail);
    },
    answer: async (requestId, a) => {
      try {
        await api(`/api/chats/${id}/requests/${encodeURIComponent(requestId)}`, { body: { answer: a } });
      } catch (e) {
        // Answered elsewhere already: drop the card.
        if (e instanceof ApiError && e.status === 409) setChat((prev) => (prev && prev.chatId === id ? { ...prev, pending: prev.pending.filter((p) => p.id !== requestId) } : prev));
        else fail(e);
      }
    },
    configure: async (patch) => {
      try {
        await api(`/api/chats/${id}/config`, { method: "PATCH", body: patch });
      } catch (e) {
        throw e;
      }
    },
    refreshModels: async () => {
      try {
        await api(`/api/chats/${id}/models/refresh`, { body: {} });
      } catch (e) {
        fail(e);
      }
    },
    handoff: async (harnessId, draft, opts, key) => {
      const prompt = draft.trim() ? draft : undefined;
      // The new chat opens with the server's own notice of where it came from; nothing is said twice here.
      const result = await api<HandoffResult>(`/api/chats/${id}/handoff`, { body: handoffRequestBody(harnessId, opts, prompt), idempotencyKey: key });
      onReplaced(result.snapshot);
    },
    continueOn: async (computer, draft, opts, targetRepo, harness, key, snapshot) => {
      const prompt = draft.trim() ? draft : undefined;
      const made = await api<{ chatId: string; snapshot?: ChatSnapshot }>(`/api/chats/${encodeURIComponent(id)}/computers/${encodeURIComponent(computer)}/continue`, { body: continueRequestBody(opts, targetRepo, prompt, harness), idempotencyKey: key });
      onReplaced(made.snapshot ?? await api<ChatSnapshot>(`/api/chats/${encodeURIComponent(made.chatId)}`));
    },
  };
}
