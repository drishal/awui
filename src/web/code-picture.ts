// A code block as a picture for the clipboard (Rune's twin is code_picture.rs): the block's text in the colours it wears on
// the page, on its own card with room around it, painted on a canvas at twice its size. Lines past the widest wrap.

/** A run of text in one ink. */
export interface Ink {
  text: string;
  color: string;
  font: string;
}

const MARGIN = 40;
const PAD = 14;
const SCALE = 2;
const WIDTH = [320, 960] as const;
/** Beyond this many pixels a picture is taken less sharp, and below 1x it is refused. */
const PIXELS = 40_000_000;

/** Lines cut so none is longer than `columns` characters; a run keeps its ink across the cut. */
export function wrapInk(lines: Ink[][], columns: number): Ink[][] {
  const out: Ink[][] = [];
  for (const line of lines) {
    let row: Ink[] = [];
    let room = columns;
    out.push(row);
    for (const run of line) {
      for (let rest = [...run.text]; rest.length; ) {
        if (!room) out.push((row = [])), (room = columns);
        const part = rest.slice(0, room);
        row.push({ ...run, text: part.join("") });
        room -= part.length;
        rest = rest.slice(part.length);
      }
    }
  }
  return out;
}

/** The block's lines as drawn: every text node with its own computed ink. */
function inkOf(code: Element): Ink[][] {
  const lines: Ink[][] = [[]];
  const numbered = code.querySelectorAll(".cl");
  for (const [i, part] of (numbered.length ? [...numbered] : [code]).entries()) {
    if (i) lines.push([]);
    const walk = document.createTreeWalker(part, NodeFilter.SHOW_TEXT);
    while (walk.nextNode()) {
      const style = getComputedStyle(walk.currentNode.parentElement as Element);
      const ink = { color: style.color, font: `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}` };
      for (const [k, text] of (walk.currentNode.textContent ?? "").replace(/\t/g, "    ").split("\n").entries()) {
        if (k) lines.push([]);
        if (text) (lines.at(-1) as Ink[]).push({ ...ink, text });
      }
    }
  }
  while (lines.length > 1 && !lines.at(-1)?.length) lines.pop();
  return lines;
}

async function paint(block: HTMLElement): Promise<Blob> {
  const pre = block.querySelector("pre");
  const canvas = document.createElement("canvas");
  const ctx = canvas.getContext("2d");
  if (!pre || !ctx) throw new Error("There is nothing to draw");
  const code = pre.querySelector("code") ?? pre;
  const label = block.querySelector(".code-lang");
  const style = getComputedStyle(code);
  const font = `${style.fontSize} ${style.fontFamily}`;
  const lineHeight = parseFloat(style.lineHeight) || parseFloat(style.fontSize) * 1.6;
  ctx.font = font;
  const letter = ctx.measureText("0").width;
  const lines = wrapInk(inkOf(code), Math.floor(WIDTH[1] / letter));
  const longest = Math.max(...lines.map((line) => line.reduce((sum, run) => sum + ctx.measureText(run.text).width, 0)));
  const width = Math.max(WIDTH[0], Math.ceil(longest)) + 2 * PAD;
  const head = label ? 30 : 0;
  const height = head + lines.length * lineHeight + 24;
  const [fullWidth, fullHeight] = [width + 2 * MARGIN, height + 2 * MARGIN];
  const scale = Math.min(SCALE, Math.sqrt(PIXELS / (fullWidth * fullHeight)));
  if (scale < 1) throw new Error("This code is too long for one picture");
  canvas.width = Math.round(fullWidth * scale);
  canvas.height = Math.round(fullHeight * scale);
  ctx.scale(scale, scale);
  const card = getComputedStyle(pre);
  ctx.fillStyle = getComputedStyle(document.body).backgroundColor;
  ctx.fillRect(0, 0, fullWidth, fullHeight);
  ctx.beginPath();
  ctx.roundRect(MARGIN, MARGIN, width, height, 10);
  ctx.fillStyle = card.backgroundColor;
  ctx.fill();
  ctx.strokeStyle = card.borderBottomColor;
  ctx.stroke();
  ctx.textBaseline = "middle";
  if (label) {
    ctx.font = `11px ${style.fontFamily}`;
    ctx.fillStyle = getComputedStyle(label).color;
    ctx.fillText(label.textContent ?? "", MARGIN + PAD, MARGIN + 20);
  }
  for (const [i, line] of lines.entries()) {
    let x = MARGIN + PAD;
    for (const run of line) {
      ctx.font = run.font;
      ctx.fillStyle = run.color;
      ctx.fillText(run.text, x, MARGIN + head + 12 + (i + 0.5) * lineHeight);
      x += ctx.measureText(run.text).width;
    }
  }
  return new Promise((done, failed) => canvas.toBlob((blob) => (blob ? done(blob) : failed(new Error("The picture could not be made"))), "image/png"));
}

/** Copies a block as a picture; undefined where the browser has no picture clipboard. */
export function copyCodePicture(block: HTMLElement | null): Promise<void> | undefined {
  if (!block || !navigator.clipboard?.write || typeof ClipboardItem === "undefined") return undefined;
  // The clipboard takes the promise, so the write still counts as the press's own.
  return navigator.clipboard.write([new ClipboardItem({ "image/png": paint(block) })]);
}
