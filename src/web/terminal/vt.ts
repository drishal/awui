// Typed bindings over libghostty-vt's C API, compiled to WebAssembly (the official 1.0.2 build vendored beside this
// file; scripts/fetch-ghostty-vt.mjs re-downloads and verifies it). The engine is Ghostty's terminal emulator without
// a renderer: it parses the VT stream, keeps the screen and scrollback, answers the shell's queries (DA1, DSR, ...),
// encodes keys and pastes, and formats text. The drawing is ours (a later commit); this file only talks to the engine.
//
// Three rules shape it:
//  - Nothing about the C structs is written down here. Every offset, size, enum value and bit position is read from
//    `ghostty_type_json()` when the module loads, so a library upgrade that moves a field throws a clear error at
//    load instead of reading garbage later. (The way of reading it follows aurigax-ai/ghostty-web, MIT; see
//    docs/credits.md.)
//  - Memory is the module's own linear memory and can move whenever it grows, so no view of `memory.buffer` is kept
//    across a call into the engine.
//  - The engine has no imports. Callbacks it makes (the reply to a query) are WebAssembly functions in its function
//    table; a four-line module built at run time turns a JavaScript function into one (`trampoline`).
//
// No DOM here: it runs in a browser, a worker, or Node (tests/unit/ghostty-vt.test.ts uses the real module).

const encoder = new TextEncoder();
const decoder = new TextDecoder();

const SUCCESS = 0;
const OUT_OF_SPACE = -3;

/** A call into the engine that did not succeed. */
export class VtError extends Error {
  constructor(readonly call: string, readonly result: number) {
    super(`libghostty-vt: ${call} returned ${result}`);
  }
}

// -- The module's own description of its types ------------------------------------------------------------------

interface TypeInfo {
  kind: string;
  size: number;
  fields?: Record<string, { offset: number; size: number }>;
  bits?: Record<string, { lsb: number; width: number }>;
  values?: Record<string, number>;
}

type Fn = (...args: number[]) => number;

interface VtExports {
  memory: WebAssembly.Memory;
  __indirect_function_table: WebAssembly.Table;
  [name: string]: unknown;
}

/** Bytes of a module that imports one function and exports it again: a JavaScript function as a table entry. */
function trampoline(params: number): Uint8Array {
  const leb = (n: number): number[] => { const out: number[] = []; do { let b = n & 0x7f; n >>>= 7; if (n !== 0) b |= 0x80; out.push(b); } while (n !== 0); return out; };
  const section = (id: number, body: number[]) => [id, ...leb(body.length), ...body];
  // type (i32 × params) -> (); import e.f; export f
  const type = [1, 0x60, params, ...Array<number>(params).fill(0x7f), 0];
  return new Uint8Array([0, 0x61, 0x73, 0x6d, 1, 0, 0, 0, ...section(1, type), ...section(2, [1, 1, 0x65, 1, 0x66, 0, 0]), ...section(7, [1, 1, 0x66, 0, 0])]);
}

class Abi {
  private readonly types: Record<string, TypeInfo>;
  private readonly freeSlots: number[] = [];
  /** The module's version string and build facts, for diagnostics. */
  readonly libraryVersion: string;
  private input: { ptr: number; len: number } = { ptr: 0, len: 0 };

  constructor(readonly exports: VtExports) {
    const at = (exports["ghostty_type_json"] as Fn)();
    const bytes = new Uint8Array(exports.memory.buffer);
    let end = at;
    while (bytes[end] !== 0) end++;
    const json = JSON.parse(decoder.decode(bytes.subarray(at, end))) as { types: Record<string, TypeInfo>; library_version?: string };
    this.types = json.types;
    this.libraryVersion = json.library_version ?? "unknown";
  }

  fn(name: string): Fn {
    const f = this.exports[name];
    if (typeof f !== "function") throw new Error(`libghostty-vt has no export ${name}`);
    return f as Fn;
  }
  call(name: string, ...args: number[]): number { return this.fn(name)(...args); }
  check(name: string, ...args: number[]): void {
    const result = this.call(name, ...args);
    if (result !== SUCCESS) throw new VtError(name, result);
  }

  private type(type: string): TypeInfo {
    const t = this.types[type];
    if (!t) throw new Error(`libghostty-vt has no type ${type}`);
    return t;
  }
  sizeOf(type: string): number { return this.type(type).size; }
  offset(type: string, field: string): number {
    const f = this.type(type).fields?.[field];
    if (!f) throw new Error(`libghostty-vt type ${type} has no field ${field}`);
    return f.offset;
  }
  bits(type: string, field: string): { lsb: number; width: number } {
    const b = this.type(type).bits?.[field];
    if (!b) throw new Error(`libghostty-vt type ${type} has no bit field ${field}`);
    return b;
  }
  enumValue(type: string, key: string): number {
    const v = this.type(type).values?.[key];
    if (v === undefined) throw new Error(`libghostty-vt enum ${type} has no value ${key}`);
    return v;
  }

  u8(): Uint8Array { return new Uint8Array(this.exports.memory.buffer); }
  view(): DataView { return new DataView(this.exports.memory.buffer); }

  alloc(len: number): number {
    const ptr = this.call("ghostty_wasm_alloc", len);
    if (ptr === 0) throw new VtError("ghostty_wasm_alloc", -1);
    this.u8().fill(0, ptr, ptr + len);
    return ptr;
  }
  free(ptr: number, len: number): void { this.call("ghostty_wasm_free", ptr, len); }
  with<T>(len: number, use: (ptr: number) => T): T {
    const ptr = this.alloc(len);
    try { return use(ptr); } finally { this.free(ptr, len); }
  }
  /** UTF-8 text or bytes in a buffer that lives until the next input() call. */
  inputBytes(data: string | Uint8Array): { ptr: number; len: number } {
    const max = typeof data === "string" ? data.length * 3 : data.length;
    if (max > this.input.len) {
      if (this.input.ptr) this.free(this.input.ptr, this.input.len);
      this.input = { ptr: 0, len: 0 };
      const len = Math.max(max, 4096);
      this.input = { ptr: this.call("ghostty_wasm_alloc", len), len };
      if (this.input.ptr === 0) throw new VtError("ghostty_wasm_alloc", -1);
    }
    const target = this.u8().subarray(this.input.ptr, this.input.ptr + this.input.len);
    const written = typeof data === "string" ? encoder.encodeInto(data, target).written : (target.set(data), data.length);
    return { ptr: this.input.ptr, len: written };
  }
  /** Runs a constructor that stores an opaque handle through an out-slot and returns that handle. */
  handle(name: string, make: (slot: number) => number): number {
    const slot = this.call("ghostty_wasm_alloc_opaque");
    if (slot === 0) throw new VtError("ghostty_wasm_alloc_opaque", -1);
    try {
      const result = make(slot);
      if (result !== SUCCESS) throw new VtError(name, result);
      return this.call("ghostty_wasm_take_opaque", slot);
    } finally { this.call("ghostty_wasm_free_opaque", slot); }
  }
  /** Puts `fn` in the function table and returns its index, which is its C function pointer. */
  callback(params: number, fn: (...args: number[]) => void): number {
    const instance = new WebAssembly.Instance(new WebAssembly.Module(trampoline(params) as BufferSource), { e: { f: fn } });
    const table = this.exports.__indirect_function_table;
    const index = this.freeSlots.pop() ?? table.grow(1);
    table.set(index, instance.exports["f"] as unknown as Function);
    return index;
  }
  dropCallback(index: number): void {
    this.exports.__indirect_function_table.set(index, null);
    this.freeSlots.push(index);
  }
}

// -- Public shapes ------------------------------------------------------------------------------------------------

/** Style bits of a cell (the engine's own GhosttyStyleFlags, resolved from its type description). */
export interface CellFlags {
  bold: number;
  italic: number;
  faint: number;
  blink: number;
  inverse: number;
  invisible: number;
  strikethrough: number;
  overline: number;
  /** Mask and shift of the underline style (0 none, 1 single, 2 double, 3 curly, 4 dotted, 5 dashed). */
  underlineMask: number;
  underlineShift: number;
}

/** A row of the viewport as flat arrays, reused between rows: read them inside the callback that receives it. */
export interface RowCells {
  /** Columns in the row. */
  cols: number;
  /** The first code point of each cell's text, 0 for an empty cell. */
  codepoint: Uint32Array;
  /** Text of the cells that hold more than one code point (a combining mark, an emoji sequence), by column. */
  graphemes: Map<number, string>;
  /** 0x00RRGGBB, or -1 for the terminal's default foreground / background. A cell's own background colour counts. */
  fg: Int32Array;
  bg: Int32Array;
  /** Style bits (see CellFlags). */
  flags: Uint16Array;
  /** 0 narrow, 1 the left half of a wide character, 2 the blank right half of one, 3 the blank before a wide one that wrapped. */
  wide: Uint8Array;
  /** Whether a mouse selection covers each cell. */
  selected: Uint8Array;
}

export type DirtyState = "clean" | "partial" | "full";
export type CursorStyle = "bar" | "block" | "underline" | "hollow";

export interface Cursor {
  /** The cursor is in the viewport (it is not when the view is scrolled up into history). */
  inViewport: boolean;
  x: number;
  y: number;
  visible: boolean;
  blinking: boolean;
  style: CursorStyle;
  /** On the blank right half of a wide character. */
  wideTail: boolean;
}

export interface ScreenColors {
  background: number;
  foreground: number;
  /** The cursor colour a program set, or null to use the foreground. */
  cursor: number | null;
  /** The 256-colour palette as 0x00RRGGBB. */
  palette: Uint32Array;
}

export interface Scrollbar {
  /** Rows in the whole screen: history and viewport. */
  total: number;
  /** Row at the top of the viewport (0 is the oldest history row). */
  offset: number;
  /** Rows the viewport shows. */
  len: number;
}

export interface TerminalOptions {
  cols: number;
  rows: number;
  /** Rows of history to keep; the byte budget below bounds memory too. Default 5000. */
  scrollbackLines?: number;
  /** Cell size in pixels, only for the engine's size reports (CSI 14 t, mouse pixels). */
  cellWidthPx?: number;
  cellHeightPx?: number;
  /** The terminal's own answers to the shell's queries (DA1, DSR, mode reports ...): bytes to send to the PTY. */
  onReply?: (bytes: Uint8Array) => void;
  /**
   * Whether the Option key on a Mac is Alt (it sends ESC and the key) rather than composing characters (Option+b is
   * "∫"). Default: off on a Mac, as Terminal.app and most terminals ship it; on everywhere else, where it has no meaning.
   * Alt as an ESC prefix is always on; this only decides what Option means.
   */
  optionAsAlt?: boolean;
  /** The colours the terminal reports to programs that ask (OSC 10/11/4 queries) and draws by default. */
  theme?: TerminalTheme;
  /** The title a program set (OSC 0 / OSC 2). */
  onTitle?: (title: string) => void;
  /** A program rang the bell (BEL). */
  onBell?: () => void;
  // Clipboard access by programs (OSC 52 and its kin) is deliberately not an option: a program in the terminal must
  // not be able to write to, or read, the user's clipboard. The engine's clipboard callbacks are never installed.
}

/** Colours as 0x00RRGGBB. */
export interface TerminalTheme {
  foreground: number;
  background: number;
  /** The cursor colour; omitted, the cursor takes the foreground. */
  cursor?: number;
  /** Palette entries from 0: a theme usually gives the first 16, the rest keep the engine's 6x6x6 cube and greys. */
  palette?: ArrayLike<number>;
}

/** A cell in the viewport. */
export interface CellPos {
  x: number;
  y: number;
}

export type MouseButtonName = "left" | "middle" | "right" | "wheel-up" | "wheel-down" | "wheel-left" | "wheel-right";

/** A pointer event for the program, when it asked to hear about the mouse. */
export interface MouseInput {
  action: "press" | "release" | "motion";
  /** Omitted for motion with no button down. */
  button?: MouseButtonName;
  /** Position in device pixels from the top-left of the grid (the surface the cell size was measured on). */
  x: number;
  y: number;
  mods?: number;
}

/** Whether this browser is on a Mac (the only place Option composes characters). */
export function onMac(): boolean {
  const nav = typeof navigator === "undefined" ? undefined : navigator;
  return nav !== undefined && /Mac|iPhone|iPad/i.test(nav.platform || nav.userAgent || "");
}

/** What the engine wants to know about a key press; see Terminal.encodeKey. */
export interface KeyInput {
  /** The physical key, by the engine's name for it ("A", "ENTER", "ARROW_UP", "DIGIT_1", "F5" ...). */
  key: string;
  action?: "press" | "repeat" | "release";
  /** GHOSTTY_MODS bits: use `Mods`. */
  mods?: number;
  /** Mods the layout already used to make `text` (Shift for a capital): the engine does not apply them again. */
  consumedMods?: number;
  /** The text the key produces with the current layout and mods, if any. */
  text?: string;
  /** The code point of the key with no mods (the lower-case letter), for the kitty keyboard protocol. */
  unshiftedCodepoint?: number;
  composing?: boolean;
}

/** Modifier bits of KeyInput.mods (GHOSTTY_MODS_*). */
export const Mods = { shift: 1 << 0, ctrl: 1 << 1, alt: 1 << 2, super: 1 << 3, capsLock: 1 << 4, numLock: 1 << 5 } as const;

/** A DEC private mode's number as the engine packs it (bit 15 marks an ANSI mode). */
const decMode = (n: number) => n;
const MODE_BRACKETED_PASTE = decMode(2004);
const MODE_GRAPHEME_CLUSTER = decMode(2027);
const MODE_FOCUS_EVENT = decMode(1004);
const MODE_CURSOR_KEYS = decMode(1);

// Scrollback: the engine counts history by memory (a page of cells, styles and graphemes), not by rows. Both limits
// are set: five thousand rows is what a terminal here is expected to keep, and the byte budget is a ceiling that
// holds even for very wide, very styled output. At 200 columns a row is about 1.6 KB of cells, so 5000 rows is
// around 8 MB; the ceiling sits above that so the line limit is the one normally reached. The library's own
// default is 10 000 bytes, a screenful and no history, so leaving both unset would silently drop scrollback.
const DEFAULT_SCROLLBACK_LINES = 5000;
const SCROLLBACK_MAX_BYTES = 32 * 1024 * 1024;

// -- The engine ---------------------------------------------------------------------------------------------------

/** Where to read the module from: its bytes, or a (pending) fetch response. */
export type VtSource = BufferSource | Response | PromiseLike<Response>;

/** Compiles and instantiates the engine. A Response is compiled as it streams when its type is application/wasm. */
export async function loadVt(source: VtSource): Promise<Vt> {
  let instance: WebAssembly.Instance;
  const resolved = (source as PromiseLike<Response>).then ? await (source as PromiseLike<Response>) : source;
  if (typeof Response !== "undefined" && resolved instanceof Response) {
    if (!resolved.ok) throw new Error(`libghostty-vt: HTTP ${resolved.status} fetching the module`);
    const type = resolved.headers.get("content-type") ?? "";
    // Streaming compile needs application/wasm; a server that gets the type wrong still works the slower way.
    if (type.startsWith("application/wasm") && typeof WebAssembly.instantiateStreaming === "function") {
      instance = (await WebAssembly.instantiateStreaming(resolved, {})).instance;
    } else instance = await WebAssembly.instantiate(await WebAssembly.compile(await resolved.arrayBuffer()), {});
  } else {
    instance = await WebAssembly.instantiate(await WebAssembly.compile(resolved as BufferSource), {});
  }
  return new Vt(new Abi(instance.exports as unknown as VtExports));
}

/** One loaded copy of the engine; terminals made from it share its memory. */
export class Vt {
  private readonly layout: Layout;
  constructor(private readonly abi: Abi) {
    this.layout = new Layout(abi);
  }

  /** The library's version, as it reports itself. */
  get version(): string { return this.abi.libraryVersion; }

  /** Style bits as the engine numbers them. */
  get cellFlags(): CellFlags { return this.layout.flags; }

  createTerminal(options: TerminalOptions): Terminal {
    return new Terminal(this.abi, this.layout, options);
  }

  /** What the module was built with (facts a bug report wants): optimize mode and the features present. */
  buildInfo(): { simd: boolean; kittyGraphics: boolean } {
    const read = (name: string) => this.abi.with(8, (out) => { this.abi.check("ghostty_build_info", this.abi.enumValue("GhosttyBuildInfo", name), out); return this.abi.view().getUint8(out) !== 0; });
    return { simd: read("SIMD"), kittyGraphics: read("KITTY_GRAPHICS") };
  }
}

/** Every layout the bindings use, read once from the module (a missing name throws here, at load). */
class Layout {
  readonly flags: CellFlags;
  // cell (the 64-bit packed word)
  readonly cellTag: BitField;
  readonly cellCodepoint: BitField;
  readonly cellStyleId: BitField;
  readonly cellWide: BitField;
  readonly tagCodepoint: number;
  readonly tagGrapheme: number;
  readonly tagBgPalette: number;
  readonly tagBgRgb: number;
  // style
  readonly styleSize: number;
  readonly styleFlagsAt: number;
  // data keys
  readonly rsRowIterator: number;
  readonly rsDirty: number;
  readonly rsCursor: number;
  readonly rsColors: number;
  readonly rowDirty: number;
  readonly rowCells: number;
  readonly cellsRaw: number;
  readonly cellsStyle: number;
  readonly cellsGraphemesLen: number;
  readonly cellsGraphemesBuf: number;
  readonly cellsBg: number;
  readonly cellsFg: number;
  readonly cellsSelected: number;
  readonly cursorFields: Record<"viewport_has_value" | "viewport_x" | "viewport_y" | "wide_tail" | "visible" | "blinking" | "visual_style", number>;
  readonly cursorSize: number;
  readonly colorsSize: number;
  readonly colorsAt: Record<"background" | "foreground" | "cursor" | "cursor_has_value" | "palette", number>;
  readonly cursorStyles: Record<number, CursorStyle>;
  readonly dirtyValues: Record<number, DirtyState>;

  constructor(abi: Abi) {
    const flagBit = (name: string) => 1 << abi.bits("GhosttyStyleFlags", name).lsb;
    const underline = abi.bits("GhosttyStyleFlags", "underline");
    this.flags = {
      bold: flagBit("bold"), italic: flagBit("italic"), faint: flagBit("faint"), blink: flagBit("blink"), inverse: flagBit("inverse"),
      invisible: flagBit("invisible"), strikethrough: flagBit("strikethrough"), overline: flagBit("overline"),
      underlineMask: (1 << underline.width) - 1, underlineShift: underline.lsb,
    };
    this.cellTag = new BitField(abi.bits("GhosttyCell", "content_tag"));
    // `content` is a union over the tag; the code point arms all sit at bit 0 of it.
    this.cellCodepoint = new BitField({ lsb: abi.bits("GhosttyCell", "content").lsb, width: 21 });
    this.cellStyleId = new BitField(abi.bits("GhosttyCell", "style_id"));
    this.cellWide = new BitField(abi.bits("GhosttyCell", "wide"));
    this.tagCodepoint = abi.enumValue("GhosttyCellContentTag", "CODEPOINT");
    this.tagGrapheme = abi.enumValue("GhosttyCellContentTag", "CODEPOINT_GRAPHEME");
    this.tagBgPalette = abi.enumValue("GhosttyCellContentTag", "BG_COLOR_PALETTE");
    this.tagBgRgb = abi.enumValue("GhosttyCellContentTag", "BG_COLOR_RGB");
    this.styleSize = abi.sizeOf("GhosttyStyle");
    this.styleFlagsAt = abi.offset("GhosttyStyle", "flags");
    const rs = (n: string) => abi.enumValue("GhosttyRenderStateData", n);
    this.rsRowIterator = rs("ROW_ITERATOR");
    this.rsDirty = rs("DIRTY");
    this.rsCursor = rs("CURSOR");
    this.rsColors = rs("COLORS");
    this.rowDirty = abi.enumValue("GhosttyRenderStateRowData", "DIRTY");
    this.rowCells = abi.enumValue("GhosttyRenderStateRowData", "CELLS");
    const cd = (n: string) => abi.enumValue("GhosttyRenderStateRowCellsData", n);
    this.cellsRaw = cd("RAW");
    this.cellsStyle = cd("STYLE");
    this.cellsGraphemesLen = cd("GRAPHEMES_LEN");
    this.cellsGraphemesBuf = cd("GRAPHEMES_BUF");
    this.cellsBg = cd("BG_COLOR");
    this.cellsFg = cd("FG_COLOR");
    this.cellsSelected = cd("SELECTED");
    const cursorOf = (f: string) => abi.offset("GhosttyRenderStateCursor", f);
    this.cursorFields = {
      viewport_has_value: cursorOf("viewport_has_value"), viewport_x: cursorOf("viewport_x"), viewport_y: cursorOf("viewport_y"),
      wide_tail: cursorOf("wide_tail"), visible: cursorOf("visible"), blinking: cursorOf("blinking"), visual_style: cursorOf("visual_style"),
    };
    this.cursorSize = abi.sizeOf("GhosttyRenderStateCursor");
    this.colorsSize = abi.sizeOf("GhosttyRenderStateColors");
    const colorOf = (f: string) => abi.offset("GhosttyRenderStateColors", f);
    this.colorsAt = { background: colorOf("background"), foreground: colorOf("foreground"), cursor: colorOf("cursor"), cursor_has_value: colorOf("cursor_has_value"), palette: colorOf("palette") };
    this.cursorStyles = {
      [abi.enumValue("GhosttyCursorStyle", "BAR")]: "bar",
      [abi.enumValue("GhosttyCursorStyle", "BLOCK")]: "block",
      [abi.enumValue("GhosttyCursorStyle", "UNDERLINE")]: "underline",
      [abi.enumValue("GhosttyCursorStyle", "BLOCK_HOLLOW")]: "hollow",
    };
    this.dirtyValues = {
      [abi.enumValue("GhosttyRenderStateDirty", "FALSE")]: "clean",
      [abi.enumValue("GhosttyRenderStateDirty", "PARTIAL")]: "partial",
      [abi.enumValue("GhosttyRenderStateDirty", "FULL")]: "full",
    };
  }
}

/** A run of bits in a 64-bit word held as two 32-bit halves. */
class BitField {
  private readonly mask: number;
  constructor(private readonly field: { lsb: number; width: number }) {
    this.mask = field.width >= 32 ? 0xffffffff : (1 << field.width) - 1;
  }
  get(lo: number, hi: number): number {
    const { lsb, width } = this.field;
    if (lsb + width <= 32) return (lo >>> lsb) & this.mask;
    if (lsb >= 32) return (hi >>> (lsb - 32)) & this.mask;
    return (((lo >>> lsb) | (hi << (32 - lsb))) >>> 0) & this.mask;
  }
}

// -- One terminal -------------------------------------------------------------------------------------------------

export class Terminal {
  private handle: number;
  private readonly renderState: number;
  private readonly rowIterator: number;
  private readonly rowCellsHandle: number;
  private readonly keyEncoder: number;
  private readonly writePty: number;
  /** What the engine did during a call that the caller hears about afterwards, in order (see flushReplies). */
  private readonly pending: Array<{ reply: Uint8Array } | { event: "title" | "bell" }> = [];
  private readonly onReply: ((bytes: Uint8Array) => void) | undefined;
  private readonly onTitle: ((title: string) => void) | undefined;
  private readonly onBell: (() => void) | undefined;
  private readonly optionAsAlt: boolean;
  private readonly mouseEncoder: number;
  private readonly callbacks: number[] = [];
  private readonly held = new Set<string>();
  private _cols: number;
  private _rows: number;
  private cellPx: [number, number];
  private readonly row: RowCells;
  private freed = false;
  private writing = false;

  constructor(private readonly abi: Abi, private readonly layout: Layout, options: TerminalOptions) {
    if (!(options.cols > 0 && options.rows > 0)) throw new RangeError("a terminal needs at least one column and one row");
    this._cols = options.cols;
    this._rows = options.rows;
    this.cellPx = [options.cellWidthPx ?? 0, options.cellHeightPx ?? 0];
    this.onReply = options.onReply;
    this.onTitle = options.onTitle;
    this.onBell = options.onBell;
    this.optionAsAlt = options.optionAsAlt ?? !onMac();
    this.handle = abi.handle("ghostty_terminal_new", (slot) => abi.call("ghostty_terminal_new", 0, slot, options.cols, options.rows));
    this.renderState = abi.handle("ghostty_render_state_new", (slot) => abi.call("ghostty_render_state_new", 0, slot));
    this.rowIterator = abi.handle("ghostty_render_state_row_iterator_new", (slot) => abi.call("ghostty_render_state_row_iterator_new", 0, slot));
    this.rowCellsHandle = abi.handle("ghostty_render_state_row_cells_new", (slot) => abi.call("ghostty_render_state_row_cells_new", 0, slot));
    this.keyEncoder = abi.handle("ghostty_key_encoder_new", (slot) => abi.call("ghostty_key_encoder_new", 0, slot));
    // write_pty(terminal, userdata, data, len): the reply is copied out now (the engine reuses the memory) and
    // delivered once the write that caused it has returned, so a handler can safely write back to the terminal.
    this.writePty = abi.callback(4, (_t, _u, ptr, len) => { this.pending.push({ reply: abi.u8().slice(ptr, ptr + len) }); });
    this.mouseEncoder = abi.handle("ghostty_mouse_encoder_new", (slot) => abi.call("ghostty_mouse_encoder_new", 0, slot));
    this.option("WRITE_PTY", this.writePty);
    if (options.onTitle) {
      // Queued, not called: this runs in the middle of the engine's parse, and a handler that resized or selected then
      // would change the terminal under it. flushReplies() delivers it once the call has returned.
      this.callbacks.push(abi.callback(2, () => { this.pending.push({ event: "title" }); }));
      this.option("TITLE_CHANGED", this.callbacks.at(-1) as number);
    }
    if (options.onBell) {
      this.callbacks.push(abi.callback(2, () => { this.pending.push({ event: "bell" }); }));
      this.option("BELL", this.callbacks.at(-1) as number);
    }
    this.u32Option("SCROLLBACK_MAX_LINES", options.scrollbackLines ?? DEFAULT_SCROLLBACK_LINES);
    this.u32Option("SCROLLBACK_MAX_BYTES", SCROLLBACK_MAX_BYTES);
    // Grapheme clustering (mode 2027) on by default, so emoji sequences and combining marks share one cell.
    this.setModeDefault(MODE_GRAPHEME_CLUSTER, true);
    const n = this._cols;
    this.row = {
      cols: n, codepoint: new Uint32Array(n), graphemes: new Map(), fg: new Int32Array(n), bg: new Int32Array(n),
      flags: new Uint16Array(n), wide: new Uint8Array(n), selected: new Uint8Array(n),
    };
    if (this.cellPx[0] > 0 && this.cellPx[1] > 0) this.resize(this._cols, this._rows);
    if (options.theme) this.setTheme(options.theme);
  }

  get cols(): number { return this._cols; }
  get rows(): number { return this._rows; }

  // -- input ------------------------------------------------------------------------------------------------------

  /** Feeds the PTY's output to the emulator. Replies it generates go to `onReply` before this returns. */
  write(data: string | Uint8Array): void {
    this.alive();
    if (this.writing) throw new Error("terminal.write called from inside an onReply handler of the same write");
    const { ptr, len } = this.abi.inputBytes(data);
    if (len === 0) return;
    this.writing = true;
    try { this.abi.call("ghostty_terminal_vt_write", this.handle, ptr, len); } finally { this.writing = false; }
    this.flushReplies();
  }

  resize(cols: number, rows: number, cellWidthPx = this.cellPx[0], cellHeightPx = this.cellPx[1]): void {
    this.alive();
    if (!(cols > 0 && rows > 0)) throw new RangeError("a terminal needs at least one column and one row");
    this.abi.check("ghostty_terminal_resize", this.handle, cols, rows, cellWidthPx, cellHeightPx);
    this._cols = cols;
    this._rows = rows;
    this.cellPx = [cellWidthPx, cellHeightPx];
    // The row buffers follow the width.
    Object.assign(this.row, {
      cols, codepoint: new Uint32Array(cols), fg: new Int32Array(cols), bg: new Int32Array(cols),
      flags: new Uint16Array(cols), wide: new Uint8Array(cols), selected: new Uint8Array(cols),
    });
    // A program that asked for in-band resize reports (mode 2048) is answered by the resize itself.
    this.flushReplies();
  }

  /**
   * The bytes a key press sends to the program, honouring the modes it has set (application cursor keys, the kitty
   * keyboard protocol, ...). Alt is sent as an ESC prefix, so Alt+b is ESC b. An empty result means "send nothing".
   */
  encodeKey(input: KeyInput): Uint8Array {
    this.alive();
    const abi = this.abi;
    abi.check("ghostty_key_encoder_set_from_terminal", this.keyEncoder, this.handle);
    // set_from_terminal copies the terminal's mode 1036 (off unless a program turns it on); Alt as an ESC prefix is
    // the behaviour every other terminal here has, so it is stated. What a Mac's Option key means is the caller's choice.
    abi.with(4, (flag) => {
      abi.u8()[flag] = 1;
      abi.check("ghostty_key_encoder_set", this.keyEncoder, abi.enumValue("GhosttyKeyEncoderOption", "ALT_ESC_PREFIX"), flag);
      abi.view().setInt32(flag, abi.enumValue("GhosttyOptionAsAlt", this.optionAsAlt ? "TRUE" : "FALSE"), true);
      abi.check("ghostty_key_encoder_set", this.keyEncoder, abi.enumValue("GhosttyKeyEncoderOption", "MACOS_OPTION_AS_ALT"), flag);
    });
    const event = abi.handle("ghostty_key_event_new", (slot) => abi.call("ghostty_key_event_new", 0, slot));
    try {
      const action = { press: "PRESS", repeat: "REPEAT", release: "RELEASE" }[input.action ?? "press"];
      abi.check("ghostty_key_event_set_action", event, abi.enumValue("GhosttyKeyAction", action));
      abi.check("ghostty_key_event_set_key", event, abi.enumValue("GhosttyKey", input.key));
      abi.check("ghostty_key_event_set_mods", event, input.mods ?? 0);
      if (input.consumedMods !== undefined) abi.check("ghostty_key_event_set_consumed_mods", event, input.consumedMods);
      if (input.composing) abi.check("ghostty_key_event_set_composing", event, 1);
      if (input.unshiftedCodepoint !== undefined) abi.check("ghostty_key_event_set_unshifted_codepoint", event, input.unshiftedCodepoint);
      const encodeNow = (): Uint8Array => abi.with(128 + 4, (buf) => {
        const written = buf + 128;
        const result = abi.call("ghostty_key_encoder_encode", this.keyEncoder, event, buf, 128, written);
        if (result !== SUCCESS) throw new VtError("ghostty_key_encoder_encode", result);
        return abi.u8().slice(buf, buf + abi.view().getUint32(written, true));
      });
      if (!input.text) return encodeNow();
      // set_utf8 takes its GhosttyString by pointer (a struct larger than one scalar is passed by reference).
      const bytes = encoder.encode(input.text);
      return abi.with(bytes.length + 8, (mem) => {
        abi.u8().set(bytes, mem + 8);
        abi.view().setUint32(mem, mem + 8, true);
        abi.view().setUint32(mem + 4, bytes.length, true);
        abi.check("ghostty_key_event_set_utf8", event, mem);
        return encodeNow();
      });
    } finally { abi.call("ghostty_key_event_free", event); }
  }

  /**
   * What to send for pasted text: ESC [ 200 ~ ... ESC [ 201 ~ around it when the program turned bracketed paste on
   * (the text goes in as it is, minus any paste-end sequence inside it), and without brackets newlines become the
   * carriage returns a terminal sends for Enter.
   */
  encodePaste(text: string, bracketed = this.bracketedPaste): Uint8Array {
    this.alive();
    const bytes = encoder.encode(text);
    const cap = bytes.length + 32;
    return this.abi.with(bytes.length + cap + 4, (base) => {
      const out = base + bytes.length;
      const written = out + cap;
      this.abi.u8().set(bytes, base);
      this.abi.check("ghostty_paste_encode", base, bytes.length, bracketed ? 1 : 0, out, cap, written);
      return this.abi.u8().slice(out, out + this.abi.view().getUint32(written, true));
    });
  }

  // -- state ------------------------------------------------------------------------------------------------------

  /** A terminal mode, by DEC private number. */
  mode(number: number): boolean {
    this.alive();
    const abi = this.abi;
    return abi.with(abi.sizeOf("GhosttyTerminalModeConfig"), (cfg) => {
      abi.view().setUint16(cfg + abi.offset("GhosttyTerminalModeConfig", "mode"), number, true);
      abi.check("ghostty_terminal_get", this.handle, abi.enumValue("GhosttyTerminalData", "MODE"), cfg);
      return abi.view().getUint8(cfg + abi.offset("GhosttyTerminalModeConfig", "value")) !== 0;
    });
  }
  /** The program asked for bracketed paste (CSI ? 2004 h). */
  get bracketedPaste(): boolean { return this.mode(MODE_BRACKETED_PASTE); }
  /** The program asked for focus in/out reports (CSI ? 1004 h). */
  get focusReporting(): boolean { return this.mode(MODE_FOCUS_EVENT); }
  /** Application cursor keys (CSI ? 1 h). */
  get applicationCursorKeys(): boolean { return this.mode(MODE_CURSOR_KEYS); }
  /** The alternate screen is showing (a full-screen program), which has no scrollback. */
  get alternateScreen(): boolean {
    this.alive();
    return this.abi.with(4, (out) => {
      this.abi.check("ghostty_terminal_get", this.handle, this.abi.enumValue("GhosttyTerminalData", "ACTIVE_SCREEN"), out);
      return this.abi.view().getInt32(out, true) === this.abi.enumValue("GhosttyTerminalScreen", "ALTERNATE");
    });
  }
  /** A program asked to be told about the mouse. */
  get mouseTracking(): boolean { return this.boolData("MOUSE_TRACKING"); }

  /** Rows of history and where the viewport sits in them. */
  scrollbar(): Scrollbar {
    this.alive();
    const abi = this.abi;
    return abi.with(abi.sizeOf("GhosttyTerminalScrollbar"), (out) => {
      abi.check("ghostty_terminal_get", this.handle, abi.enumValue("GhosttyTerminalData", "SCROLLBAR"), out);
      const v = abi.view();
      const u64 = (field: string) => Number(v.getBigUint64(out + abi.offset("GhosttyTerminalScrollbar", field), true));
      return { total: u64("total"), offset: u64("offset"), len: u64("len") };
    });
  }

  /** Moves the viewport: a number of rows (negative is up), or to the top or the bottom. */
  scroll(to: number | "top" | "bottom"): void {
    this.alive();
    const abi = this.abi;
    abi.with(abi.sizeOf("GhosttyTerminalScrollViewport"), (arg) => {
      const tag = typeof to === "number" ? "DELTA" : to === "top" ? "TOP" : "BOTTOM";
      abi.view().setInt32(arg + abi.offset("GhosttyTerminalScrollViewport", "tag"), abi.enumValue("GhosttyTerminalScrollViewportTag", tag), true);
      if (typeof to === "number") abi.view().setInt32(arg + abi.offset("GhosttyTerminalScrollViewport", "value"), Math.trunc(to), true);
      abi.call("ghostty_terminal_scroll_viewport", this.handle, arg);
    });
  }

  // -- drawing ----------------------------------------------------------------------------------------------------

  /** Takes what changed since the last update. Draw `dirty` rows with forEachRow, then call clean(). */
  update(): DirtyState {
    this.alive();
    this.abi.check("ghostty_render_state_update", this.renderState, this.handle);
    return this.abi.with(4, (out) => {
      this.abi.check("ghostty_render_state_get", this.renderState, this.layout.rsDirty, out);
      const state = this.layout.dirtyValues[this.abi.view().getInt32(out, true)];
      if (!state) throw new Error("libghostty-vt reported an unknown dirty state");
      return state;
    });
  }

  /** Marks everything drawn: the next update() reports only what changes after this. */
  clean(): void {
    this.alive();
    this.abi.check("ghostty_render_state_clean", this.renderState);
  }

  cursor(): Cursor {
    this.alive();
    const abi = this.abi;
    return abi.with(this.layout.cursorSize, (out) => {
      abi.view().setUint32(out, this.layout.cursorSize, true);
      abi.check("ghostty_render_state_get", this.renderState, this.layout.rsCursor, out);
      const v = abi.view();
      const f = this.layout.cursorFields;
      return {
        inViewport: v.getUint8(out + f.viewport_has_value) !== 0, x: v.getUint16(out + f.viewport_x, true), y: v.getUint16(out + f.viewport_y, true),
        visible: v.getUint8(out + f.visible) !== 0, blinking: v.getUint8(out + f.blinking) !== 0, wideTail: v.getUint8(out + f.wide_tail) !== 0,
        style: this.layout.cursorStyles[v.getInt32(out + f.visual_style, true)] ?? "block",
      };
    });
  }

  colors(): ScreenColors {
    this.alive();
    const abi = this.abi;
    return abi.with(this.layout.colorsSize, (out) => {
      abi.view().setUint32(out, this.layout.colorsSize, true);
      abi.check("ghostty_render_state_get", this.renderState, this.layout.rsColors, out);
      const v = abi.view();
      const at = this.layout.colorsAt;
      const rgb = (p: number) => (v.getUint8(p) << 16) | (v.getUint8(p + 1) << 8) | v.getUint8(p + 2);
      const palette = new Uint32Array(256);
      for (let i = 0; i < 256; i++) palette[i] = rgb(out + at.palette + i * 3);
      return { background: rgb(out + at.background), foreground: rgb(out + at.foreground), cursor: v.getUint8(out + at.cursor_has_value) !== 0 ? rgb(out + at.cursor) : null, palette };
    });
  }

  /**
   * Calls `visit` for each row of the viewport that changed since clean() (or every row, with `all`), top to bottom,
   * with its cells. The cells object is reused: read it inside `visit`.
   */
  forEachRow(visit: (y: number, cells: RowCells) => void, all = false): void {
    this.alive();
    const abi = this.abi;
    const L = this.layout;
    const slot = abi.alloc(8);
    try {
      abi.view().setUint32(slot, this.rowIterator, true);
      abi.check("ghostty_render_state_get", this.renderState, L.rsRowIterator, slot);
      const yOut = slot + 4;
      let y = -1;
      while (all ? abi.call("ghostty_render_state_row_iterator_next", this.rowIterator) !== 0 : abi.call("ghostty_render_state_row_iterator_next_dirty", this.rowIterator, yOut) !== 0) {
        y = all ? y + 1 : abi.view().getUint16(yOut, true);
        this.readRow();
        visit(y, this.row);
      }
    } finally { abi.free(slot, 8); }
  }

  private readRow(): void {
    const abi = this.abi;
    const L = this.layout;
    const row = this.row;
    row.graphemes.clear();
    // Out-slot for the row's cell iterator, then one scratch area for every per-cell read.
    abi.with(4, (slot) => {
      abi.view().setUint32(slot, this.rowCellsHandle, true);
      abi.check("ghostty_render_state_row_get", this.rowIterator, L.rowCells, slot);
    });
    const raw = abi.alloc(8 + L.styleSize + 12 + 4 + 8);
    const style = raw + 8;
    const colorOut = style + L.styleSize;
    const cpBuf = colorOut + 4; // GhosttyCodepointBuffer {ptr, cap, len}
    const small = cpBuf + 12;
    const CAP = 16;
    const cpMem = abi.alloc(CAP * 4);
    try {
      for (let x = 0; x < row.cols; x++) {
        if (abi.call("ghostty_render_state_row_cells_next", this.rowCellsHandle) === 0) {
          row.codepoint[x] = 0; row.fg[x] = -1; row.bg[x] = -1; row.flags[x] = 0; row.wide[x] = 0; row.selected[x] = 0;
          continue;
        }
        abi.check("ghostty_render_state_row_cells_get", this.rowCellsHandle, L.cellsRaw, raw);
        const v = abi.view();
        const lo = v.getUint32(raw, true);
        const hi = v.getUint32(raw + 4, true);
        const tag = L.cellTag.get(lo, hi);
        const styleId = L.cellStyleId.get(lo, hi);
        row.wide[x] = L.cellWide.get(lo, hi);
        let flags = 0;
        let fg = -1;
        let bg = -1;
        if (tag === L.tagCodepoint || tag === L.tagGrapheme) {
          const first = L.cellCodepoint.get(lo, hi);
          row.codepoint[x] = first;
          if (tag === L.tagGrapheme) {
            abi.view().setUint32(small, 0, true);
            if (abi.call("ghostty_render_state_row_cells_get", this.rowCellsHandle, L.cellsGraphemesLen, small) === SUCCESS) {
              const count = abi.view().getUint32(small, true);
              if (count > 0 && count <= CAP) {
                const w = abi.view();
                w.setUint32(cpBuf, cpMem, true); w.setUint32(cpBuf + 4, CAP, true); w.setUint32(cpBuf + 8, 0, true);
                if (abi.call("ghostty_render_state_row_cells_get", this.rowCellsHandle, L.cellsGraphemesBuf, cpBuf) === SUCCESS) {
                  const n = abi.view().getUint32(cpBuf + 8, true);
                  const points: number[] = [];
                  for (let i = 0; i < n; i++) points.push(abi.view().getUint32(cpMem + i * 4, true));
                  row.graphemes.set(x, String.fromCodePoint(...points));
                }
              }
            }
          }
        } else row.codepoint[x] = 0; // a cell that only carries a background colour
        if (styleId !== 0 || tag === L.tagBgPalette || tag === L.tagBgRgb) {
          if (abi.call("ghostty_render_state_row_cells_get", this.rowCellsHandle, L.cellsStyle, style) === SUCCESS) flags = abi.view().getUint16(style + L.styleFlagsAt, true);
          const color = (key: number): number => {
            if (abi.call("ghostty_render_state_row_cells_get", this.rowCellsHandle, key, colorOut) !== SUCCESS) return -1;
            const w = abi.view();
            return (w.getUint8(colorOut) << 16) | (w.getUint8(colorOut + 1) << 8) | w.getUint8(colorOut + 2);
          };
          fg = color(L.cellsFg);
          bg = color(L.cellsBg);
        }
        row.flags[x] = flags;
        row.fg[x] = fg;
        row.bg[x] = bg;
        abi.view().setUint8(small, 0);
        row.selected[x] = abi.call("ghostty_render_state_row_cells_get", this.rowCellsHandle, L.cellsSelected, small) === SUCCESS ? abi.view().getUint8(small) : 0;
      }
    } finally { abi.free(cpMem, CAP * 4); abi.free(raw, 8 + L.styleSize + 12 + 4 + 8); }
  }

  /** The screen as plain text: wrapped lines joined, trailing blanks and empty rows trimmed. `viewport` is just what shows. */
  text(scope: "all" | "viewport" = "all"): string {
    return this.format(scope === "viewport" ? (formatter) => this.selectViewport(formatter) : undefined);
  }

  /** Runs the plain-text formatter, after `configure` has set its options. */
  private format(configure?: (formatter: number) => void): string {
    this.alive();
    const abi = this.abi;
    const formatter = abi.handle("ghostty_formatter_terminal_new", (slot) => abi.call("ghostty_formatter_terminal_new", 0, slot, this.handle));
    try {
      configure?.(formatter);
      const written = abi.alloc(4);
      try {
        const probe = abi.call("ghostty_formatter_format_buf", formatter, 0, 0, written);
        if (probe === SUCCESS) return "";
        if (probe !== OUT_OF_SPACE) throw new VtError("ghostty_formatter_format_buf", probe);
        const need = abi.view().getUint32(written, true);
        return abi.with(need, (buf) => {
          abi.check("ghostty_formatter_format_buf", formatter, buf, need, written);
          return decoder.decode(abi.u8().subarray(buf, buf + abi.view().getUint32(written, true)));
        });
      } finally { abi.free(written, 4); }
    } finally { abi.call("ghostty_formatter_free", formatter); }
  }

  private selectViewport(formatter: number): void {
    const abi = this.abi;
    abi.with(abi.sizeOf("GhosttySelection"), (sel) => {
      this.viewportRef({ x: 0, y: 0 }, sel + abi.offset("GhosttySelection", "start"));
      this.viewportRef({ x: this._cols - 1, y: this._rows - 1 }, sel + abi.offset("GhosttySelection", "end"));
      abi.u8()[sel + abi.offset("GhosttySelection", "rectangle")] = 0;
      abi.check("ghostty_formatter_set", formatter, abi.enumValue("GhosttyFormatterOption", "SELECTION"), sel);
    });
  }

  // -- colours, title ---------------------------------------------------------------------------------------------

  /** The colours the terminal reports and draws by default; a program's own OSC 4/10/11 changes still apply on top. */
  setTheme(theme: TerminalTheme): void {
    this.alive();
    const abi = this.abi;
    const rgb = (n: number) => [(n >>> 16) & 255, (n >>> 8) & 255, n & 255];
    const setColor = (name: string, color: number | undefined) => {
      if (color === undefined) { this.option(name, 0); return; }
      abi.with(3, (p) => { abi.u8().set(rgb(color), p); this.option(name, p); });
    };
    setColor("COLOR_FOREGROUND", theme.foreground);
    setColor("COLOR_BACKGROUND", theme.background);
    setColor("COLOR_CURSOR", theme.cursor);
    if (theme.palette) {
      abi.with(768, (p) => {
        // Start from the engine's own default palette so a 16-colour theme keeps the colour cube and the greys.
        abi.check("ghostty_terminal_get", this.handle, abi.enumValue("GhosttyTerminalData", "COLOR_PALETTE_DEFAULT"), p);
        for (let i = 0; i < Math.min(256, theme.palette?.length ?? 0); i++) abi.u8().set(rgb(theme.palette?.[i] as number), p + i * 3);
        this.option("COLOR_PALETTE", p);
      });
    } else this.option("COLOR_PALETTE", 0);
  }

  /** The title a program set with OSC 0 / OSC 2, or "". */
  get title(): string {
    this.alive();
    const abi = this.abi;
    return abi.with(abi.sizeOf("GhosttyString"), (out) => {
      if (abi.call("ghostty_terminal_get", this.handle, abi.enumValue("GhosttyTerminalData", "TITLE"), out) !== SUCCESS) return "";
      const v = abi.view();
      const len = v.getUint32(out + abi.offset("GhosttyString", "len"), true);
      return len === 0 ? "" : decoder.decode(abi.u8().subarray(v.getUint32(out + abi.offset("GhosttyString", "ptr"), true), v.getUint32(out + abi.offset("GhosttyString", "ptr"), true) + len));
    });
  }

  // -- mouse and focus --------------------------------------------------------------------------------------------

  /**
   * The bytes that tell a program about a pointer event, in the format and for the events it asked for (X10, normal,
   * button, any-motion tracking; legacy, UTF-8, SGR (1006) or pixel coordinates). Empty when it asked for none, so the
   * caller keeps the event (a scroll, a selection).
   */
  encodeMouse(input: MouseInput): Uint8Array {
    this.alive();
    const abi = this.abi;
    // Until the cell size is known (the frame has not measured the font yet) there is no cell under a pointer: nothing to report.
    if (this.cellPx[0] <= 0 || this.cellPx[1] <= 0) return new Uint8Array();
    const names = { left: "LEFT", middle: "MIDDLE", right: "RIGHT", "wheel-up": "FOUR", "wheel-down": "FIVE", "wheel-left": "SIX", "wheel-right": "SEVEN" } as const;
    // Only the three real buttons stay held; a wheel notch is a press with no release.
    if ((input.button === "left" || input.button === "middle" || input.button === "right") && input.action !== "motion") {
      if (input.action === "press") this.held.add(input.button); else this.held.delete(input.button);
    }
    abi.check("ghostty_mouse_encoder_set_from_terminal", this.mouseEncoder, this.handle);
    const sizeType = "GhosttyMouseEncoderSize";
    abi.with(abi.sizeOf(sizeType) + 4, (mem) => {
      const v = abi.view();
      v.setUint32(mem, abi.sizeOf(sizeType), true);
      const set = (field: string, n: number) => v.setUint32(mem + abi.offset(sizeType, field), n, true);
      set("screen_width", this._cols * this.cellPx[0]);
      set("screen_height", this._rows * this.cellPx[1]);
      set("cell_width", this.cellPx[0]);
      set("cell_height", this.cellPx[1]);
      abi.check("ghostty_mouse_encoder_set", this.mouseEncoder, abi.enumValue("GhosttyMouseEncoderOption", "SIZE"), mem);
      const flag = mem + abi.sizeOf(sizeType);
      abi.u8()[flag] = this.held.size > 0 ? 1 : 0;
      abi.check("ghostty_mouse_encoder_set", this.mouseEncoder, abi.enumValue("GhosttyMouseEncoderOption", "ANY_BUTTON_PRESSED"), flag);
      abi.u8()[flag] = 1;
      abi.check("ghostty_mouse_encoder_set", this.mouseEncoder, abi.enumValue("GhosttyMouseEncoderOption", "TRACK_LAST_CELL"), flag);
    });
    const event = abi.handle("ghostty_mouse_event_new", (slot) => abi.call("ghostty_mouse_event_new", 0, slot));
    try {
      abi.check("ghostty_mouse_event_set_action", event, abi.enumValue("GhosttyMouseAction", { press: "PRESS", release: "RELEASE", motion: "MOTION" }[input.action]));
      if (input.button === undefined) abi.check("ghostty_mouse_event_clear_button", event);
      else abi.check("ghostty_mouse_event_set_button", event, abi.enumValue("GhosttyMouseButton", names[input.button]));
      abi.check("ghostty_mouse_event_set_mods", event, input.mods ?? 0);
      // The position is a GhosttyMousePosition (two f32) passed by pointer.
      abi.with(8, (pos) => {
        abi.view().setFloat32(pos, input.x, true);
        abi.view().setFloat32(pos + 4, input.y, true);
        abi.check("ghostty_mouse_event_set_position", event, pos);
      });
      return abi.with(64 + 4, (buf) => {
        const written = buf + 64;
        const result = abi.call("ghostty_mouse_encoder_encode", this.mouseEncoder, event, buf, 64, written);
        if (result !== SUCCESS) throw new VtError("ghostty_mouse_encoder_encode", result);
        return abi.u8().slice(buf, buf + abi.view().getUint32(written, true));
      });
    } finally { abi.call("ghostty_mouse_event_free", event); }
  }

  /** Forgets which buttons are held (the pointer left or the frame lost focus mid-drag), so the next motion is not read as a drag. */
  resetMouse(): void {
    this.alive();
    this.held.clear();
    this.abi.check("ghostty_mouse_encoder_reset", this.mouseEncoder);
  }

  /** The focus-in / focus-out report (CSI I / CSI O) a program asked for with mode 1004; empty when it did not. */
  encodeFocus(gained: boolean): Uint8Array {
    this.alive();
    if (!this.focusReporting) return new Uint8Array();
    const abi = this.abi;
    return abi.with(16 + 4, (buf) => {
      const written = buf + 16;
      abi.check("ghostty_focus_encode", abi.enumValue("GhosttyFocusEvent", gained ? "GAINED" : "LOST"), buf, 16, written);
      return abi.u8().slice(buf, buf + abi.view().getUint32(written, true));
    });
  }

  // -- selection --------------------------------------------------------------------------------------------------

  /** Selects from one viewport cell to another (inclusive, either order); `rectangle` selects a block instead of a run of lines. */
  select(start: CellPos, end: CellPos, rectangle = false): void {
    this.alive();
    const abi = this.abi;
    abi.with(abi.sizeOf("GhosttySelection"), (sel) => {
      this.viewportRef(start, sel + abi.offset("GhosttySelection", "start"));
      this.viewportRef(end, sel + abi.offset("GhosttySelection", "end"));
      abi.u8()[sel + abi.offset("GhosttySelection", "rectangle")] = rectangle ? 1 : 0;
      this.option("SELECTION", sel);
    });
  }

  /** Selects the word under a viewport cell (double click); false when there is none. */
  selectWord(at: CellPos): boolean {
    this.alive();
    const abi = this.abi;
    const type = "GhosttyTerminalSelectWordOptions";
    return abi.with(abi.sizeOf(type) + abi.sizeOf("GhosttySelection"), (mem) => {
      abi.view().setUint32(mem, abi.sizeOf(type), true);
      this.viewportRef(at, mem + abi.offset(type, "ref"));
      const out = mem + abi.sizeOf(type);
      if (abi.call("ghostty_terminal_select_word", this.handle, mem, out) !== SUCCESS) return false;
      this.option("SELECTION", out);
      return true;
    });
  }

  /** Selects the line under a viewport cell (triple click); false when there is none. */
  selectLine(at: CellPos): boolean {
    this.alive();
    const abi = this.abi;
    const type = "GhosttyTerminalSelectLineOptions";
    return abi.with(abi.sizeOf(type) + abi.sizeOf("GhosttySelection"), (mem) => {
      abi.view().setUint32(mem, abi.sizeOf(type), true);
      this.viewportRef(at, mem + abi.offset(type, "ref"));
      const out = mem + abi.sizeOf(type);
      if (abi.call("ghostty_terminal_select_line", this.handle, mem, out) !== SUCCESS) return false;
      this.option("SELECTION", out);
      return true;
    });
  }

  clearSelection(): void {
    this.alive();
    this.option("SELECTION", 0);
  }

  /** Whether anything is selected. */
  get hasSelection(): boolean {
    return this.withSelection(() => true) ?? false;
  }

  /** The selected text as it should be copied: wrapped lines joined, trailing blanks trimmed. Empty when nothing is selected. */
  selectionText(): string {
    return this.withSelection((sel) => this.format((formatter) => this.abi.check("ghostty_formatter_set", formatter, this.abi.enumValue("GhosttyFormatterOption", "SELECTION"), sel))) ?? "";
  }

  /** Runs `use` with a pointer to the current selection, or returns undefined when there is none. */
  private withSelection<T>(use: (sel: number) => T): T | undefined {
    this.alive();
    const abi = this.abi;
    return abi.with(abi.sizeOf("GhosttySelection"), (sel) => {
      const result = abi.call("ghostty_terminal_get", this.handle, abi.enumValue("GhosttyTerminalData", "SELECTION"), sel);
      return result === SUCCESS ? use(sel) : undefined;
    });
  }

  /** Fills a grid reference for a viewport cell at `out`. */
  private viewportRef(at: CellPos, out: number): void {
    const abi = this.abi;
    abi.with(abi.sizeOf("GhosttyPoint"), (point) => {
      const v = abi.view();
      v.setInt32(point + abi.offset("GhosttyPoint", "tag"), abi.enumValue("GhosttyPointTag", "VIEWPORT"), true);
      const coord = point + abi.offset("GhosttyPoint", "value");
      v.setUint16(coord + abi.offset("GhosttyPointCoordinate", "x"), Math.max(0, Math.min(this._cols - 1, at.x)), true);
      v.setUint32(coord + abi.offset("GhosttyPointCoordinate", "y"), Math.max(0, Math.min(this._rows - 1, at.y)), true);
      abi.check("ghostty_terminal_grid_ref", this.handle, point, out);
    });
  }

  // -- teardown ---------------------------------------------------------------------------------------------------

  /** Releases the engine's memory for this terminal. The object is unusable afterwards. */
  dispose(): void {
    if (this.freed) return;
    this.freed = true;
    const abi = this.abi;
    abi.call("ghostty_key_encoder_free", this.keyEncoder);
    abi.call("ghostty_mouse_encoder_free", this.mouseEncoder);
    abi.call("ghostty_render_state_row_cells_free", this.rowCellsHandle);
    abi.call("ghostty_render_state_row_iterator_free", this.rowIterator);
    abi.call("ghostty_render_state_free", this.renderState);
    abi.call("ghostty_terminal_free", this.handle);
    abi.dropCallback(this.writePty);
    for (const index of this.callbacks) abi.dropCallback(index);
  }

  // -- helpers ----------------------------------------------------------------------------------------------------

  private alive(): void {
    if (this.freed) throw new Error("terminal used after dispose()");
  }
  /**
   * Hands the caller what the engine produced during the call that just returned (replies to queries, a new title,
   * the bell), in the order it happened. Never from inside the engine's own callback, so a handler may use the terminal.
   */
  private flushReplies(): void {
    if (this.pending.length === 0) return;
    const batch = this.pending.splice(0);
    // The title is read at delivery, so several title changes in one write are one delivery (of the last one).
    const lastTitle = batch.findLastIndex((item) => "event" in item && item.event === "title");
    for (const [i, item] of batch.entries()) {
      // A handler may dispose the terminal; nothing after that is delivered.
      if (this.freed) return;
      if ("reply" in item) this.onReply?.(item.reply);
      else if (item.event === "title") { if (i === lastTitle) this.onTitle?.(this.title); }
      else this.onBell?.();
    }
  }
  /** Sets an option whose value is passed directly (a function pointer or a number). */
  private option(name: string, value: number): void {
    this.abi.check("ghostty_terminal_set", this.handle, this.abi.enumValue("GhosttyTerminalOption", name), value);
  }
  private u32Option(name: string, value: number): void {
    this.abi.with(4, (p) => {
      this.abi.view().setUint32(p, value >>> 0, true);
      this.option(name, p);
    });
  }
  private setModeDefault(mode: number, value: boolean): void {
    const abi = this.abi;
    abi.with(abi.sizeOf("GhosttyTerminalModeConfig"), (cfg) => {
      abi.view().setUint16(cfg + abi.offset("GhosttyTerminalModeConfig", "mode"), mode, true);
      abi.u8()[cfg + abi.offset("GhosttyTerminalModeConfig", "value")] = value ? 1 : 0;
      this.option("MODE_DEFAULT", cfg);
    });
  }
  private boolData(name: string): boolean {
    this.alive();
    return this.abi.with(4, (out) => {
      const result = this.abi.call("ghostty_terminal_get", this.handle, this.abi.enumValue("GhosttyTerminalData", name), out);
      return result === SUCCESS && this.abi.view().getUint8(out) !== 0;
    });
  }
}
