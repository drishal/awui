import { dataUrl, imageFiles, pendingImage } from "../../../src/web/images.js";
import type { ImageAttachment } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

// The case argument is the next id: browser counter state becomes explicit input.
const file = (type: string | null, name = "file", size = 10) => ({ type: type ?? "", name, size });
const files = [
  null,
  undefined,
  [],
  [file("image/png")],
  [file("image/png", "a.png", 0), file("text/plain", "notes.txt", 3), file("image/gif", "b.gif", 100), file("application/pdf", "doc.pdf")],
  [file("IMAGE/png"), file("Image/png"), file(" image/png")],
  [file("image/"), file("image/svg+xml"), file("image/avif")],
  [file("", "empty"), file(null, "unknown")],
  [file("image/webp", "東京 🎨.webp", 5242880)],
  [file("image/", "no-format"), file("text/image/png"), file("/image/png")],
];
const attachments: ImageAttachment[] = [
  { mimeType: "image/png", data: "" },
  { mimeType: "image/jpeg", data: "AQID" },
  { mimeType: "image/gif", data: "a+b/=" },
  { mimeType: "image/webp", data: "AAAA" },
  { mimeType: "image/png", data: "SGVsbG8sIOS4lueVjA==" },
  { mimeType: "image/webp", data: "8J+OKg==" },
  { mimeType: "image/gif", data: "A" },
];
const cases: Array<[string, unknown[]]> = [
  ...files.map((input): [string, unknown[]] => ["imageFiles", [input]]),
  ...attachments.map((image): [string, unknown[]] => ["dataUrl", [image]]),
  ...[1, 2, 3, 4, 5, 6, 7, 8, 9].map((next, i): [string, unknown[]] => [
    "pendingImage", [{ ...attachments[i % attachments.length], width: i === 0 ? null : i * 20, height: i === 1 ? null : i * 10 }, next],
  ]),
];
const imageId = (image: ImageAttachment & { width: number | null; height: number | null }, _next: number) => pendingImage(image);
export const golden: GoldenModule = { name: "images", fns: { dataUrl, imageFiles, pendingImage: imageId } as unknown as Record<string, Fn>, cases };
