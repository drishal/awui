// Pasted, dropped, or picked images → attachments the server accepts. A model
// gets at most 2000 px a side and 4.5 MB of base64; the server separately keeps
// the original file for the agent's read tool. Redraw to PNG, or JPEG when PNG
// is still too big. High-quality JPEG passes keep shrinking towards that bound.
import { IMAGE_MIME_TYPES, type ImageAttachment, type ImageMimeType, MAX_IMAGE_SIDE, MAX_IMAGE_BYTES } from "../shared/protocol.js";

const MAX_INLINE_BYTES = 3_375_000;
export interface PendingImage extends ImageAttachment {
  /** Local key; crypto.randomUUID is missing on plain-HTTP LAN pages. */
  id: number;
  /** Pixel size as sent, for the thumbnail's label; null when the browser could not measure it. */
  width: number | null;
  height: number | null;
}

let nextId = 1;

/** An image kept elsewhere (the prompt stash) back as one waiting in the composer. */
export function pendingImage(image: ImageAttachment & { width: number | null; height: number | null }): PendingImage {
  return { id: nextId++, mimeType: image.mimeType, data: image.data, width: image.width, height: image.height };
}

const accepted = (type: string): type is ImageMimeType => (IMAGE_MIME_TYPES as readonly string[]).includes(type);

/** The image files in a paste or drop. */
export function imageFiles(files: FileList | null | undefined): File[] {
  return files ? [...files].filter((f) => f.type.startsWith("image/")) : [];
}

export function dataUrl(image: ImageAttachment): string {
  return `data:${image.mimeType};base64,${image.data}`;
}

function toBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const url = String(reader.result);
      resolve(url.slice(url.indexOf(",") + 1));
    };
    reader.onerror = () => reject(reader.error ?? new Error("Could not read the image"));
    reader.readAsDataURL(blob);
  });
}

async function redraw(file: Blob): Promise<Blob> {
  let bitmap: ImageBitmap;
  try {
    bitmap = await createImageBitmap(file);
  } catch {
    throw new Error("That file is not an image this browser can read");
  }
  const scale = Math.min(1, MAX_IMAGE_SIDE / Math.max(bitmap.width, bitmap.height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(bitmap.width * scale));
  canvas.height = Math.max(1, Math.round(bitmap.height * scale));
  canvas.getContext("2d")?.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  bitmap.close();
  const encode = (type: string, quality?: number) => new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, type, quality));
  const png = await encode("image/png");
  if (png && png.size <= MAX_INLINE_BYTES) return png;
  // The bound is on encoded bytes. Size only shrinks, never grows: a 20 MB
  // original is already readable as a file, while the inline copy gets smaller.
  for (const quality of [0.88, 0.76, 0.64, 0.52, 0.4]) {
    const jpeg = await encode("image/jpeg", quality);
    if (jpeg && jpeg.size <= MAX_INLINE_BYTES) return jpeg;
  }
  throw new Error("That image is too large, even after shrinking it");
}
async function measure(blob: Blob): Promise<{ width: number | null; height: number | null }> {
  try {
    const bitmap = await createImageBitmap(blob);
    const size = { width: bitmap.width, height: bitmap.height };
    bitmap.close();
    return size;
  } catch {
    return { width: null, height: null };
  }
}

async function fitsSide(blob: Blob): Promise<boolean> {
  const size = await measure(blob);
  return size.width !== null && size.height !== null && Math.max(size.width, size.height) <= MAX_IMAGE_SIDE;
}


export async function prepareImage(file: File): Promise<PendingImage> {
  if (!accepted(file.type)) throw new Error("That image type is not supported");
  if (file.size <= MAX_INLINE_BYTES && await fitsSide(file)) return prepared(file);
  // Every supported type past either bound is redrawn, even when it can be
  // decoded at its original size. If it exceeds 20 MiB, shrink before storing.
  const resized = await redraw(file);
  const [data, size] = await Promise.all([toBase64(resized), measure(resized)]);
  if (!accepted(resized.type)) throw new Error("That image type is not supported");
  if (resized.size > MAX_IMAGE_BYTES) throw new Error("That image is larger than the 20 MiB file limit");
  return { id: nextId++, mimeType: resized.type, data, ...size };
}

async function prepared(blob: Blob): Promise<PendingImage> {
  if (!accepted(blob.type)) throw new Error("That image type is not supported");
  const [data, size] = await Promise.all([toBase64(blob), measure(blob)]);
  return { id: nextId++, mimeType: blob.type, data, ...size };
}


/** A sent prompt's images, fetched back from the server to send again (retry, edit); the ones it no longer holds are left out. */
export async function sentAttachments(refs: ReadonlyArray<{ id: string; mimeType: string }>): Promise<ImageAttachment[]> {
  const out: ImageAttachment[] = [];
  for (const ref of refs) {
    if (!accepted(ref.mimeType)) continue;
    try {
      const res = await fetch(`/api/images/${ref.id}`, { credentials: "same-origin" });
      if (res.ok) out.push({ mimeType: ref.mimeType, data: await toBase64(await res.blob()) });
    } catch {
      // gone: send without it
    }
  }
  return out;
}
