// The line a send carries for each pasted image: where the original is saved, so
// a model without vision (or a harness that drops inline images) can still read
// it. It trails the person's words, so a session's title stays their first line,
// and clients hide it when they draw the prompt: the image tiles already show it.

/** The note for one saved image, as the agent reads it. */
export function imageNoteLine(file: string): string {
  return `[Image is saved as ${file}. Read that file with your tools rather than asking me to resend it.]`;
}

/** A prompt as the person wrote it: every image note line taken out, and the blank lines it leaves trimmed. */
export function withoutImageNotes(text: string): string {
  if (!text.includes("[Image is saved as ")) return text;
  return text.split("\n").filter((line) => !/^\[Image is saved as \S.* Read that file with your tools rather than asking me to resend it\.\]$/.test(line)).join("\n").trim();
}
