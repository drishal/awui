// Images become files before any model sees them. Vision metadata controls only
// whether a second, inline copy goes too: unknown means yes, as the model pickers do.
import type { ImageAttachment, ModelInfo } from "../shared/protocol.js";
import { imageAttachmentLine, storeImage } from "./paste-store.js";

export interface MessageImages {
  text: string;
  images: ImageAttachment[];
}

/** Keep every pasted original, and send inline content only to a model that declares vision. */
export async function prepareImages(chatId: string, text: string, images: ImageAttachment[], models: ModelInfo[], model: string | null): Promise<MessageImages> {
  const files = await Promise.all(images.map((image) => storeImage(chatId, image)));
  if (models.find((entry) => entry.key === model)?.vision === false) images = [];
  return { text: files.length > 0 ? [text, files.map(imageAttachmentLine).join("\n")].filter(Boolean).join("\n\n") : text, images };
}
