//! awui's own 16px icons, generated from `src/web/icons.tsx` by `scripts/gen-rune-icons.py`: one grid, a 1.5 stroke,
//! round caps. Do not edit by hand; the web's file is the source and this one is its 1:1 native copy. A circle or
//! rect in the TSX becomes a path here, and an element the TSX fills (the dots of "more" and "grip") is in `fill`.

/// One icon: the strokes, and the parts that are filled with the same colour.
#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    pub stroke: &'static str,
    pub fill: &'static str,
}

/// `IconFile`.
pub const FILE: Glyph = Glyph { stroke: "M4 1.75h5l3 3v9.5H4zM9 1.75v3h3M6 8h4M6 10.5h4", fill: "" };
/// `IconEdit`.
pub const EDIT: Glyph = Glyph { stroke: "M10.5 2.5l3 3-7.75 7.75H2.75v-3zM9 4l3 3", fill: "" };
/// `IconFilePlus`.
pub const FILE_PLUS: Glyph = Glyph { stroke: "M4 1.75h5l3 3v9.5H4zM8 7v4.5M5.75 9.25h4.5", fill: "" };
/// `IconTerminal`.
pub const TERMINAL: Glyph = Glyph { stroke: "M3.75 2.75h8.5a2 2 0 0 1 2 2v6.5a2 2 0 0 1 -2 2h-8.5a2 2 0 0 1 -2 -2v-6.5a2 2 0 0 1 2 -2zM4.5 6.25l2 1.75-2 1.75M8 10.25h3.25", fill: "" };
/// `IconFlask`.
pub const FLASK: Glyph = Glyph { stroke: "M6.25 1.75h3.5M6.75 1.75v4.5L2.9 12.4a1.2 1.2 0 001.05 1.85h8.1a1.2 1.2 0 001.05-1.85L9.25 6.25v-4.5M4.6 10h6.8", fill: "" };
/// `IconFilter`.
pub const FILTER: Glyph = Glyph { stroke: "M2.5 3.5h11l-4.25 4.5v4L6.75 13V8L2.5 3.5z", fill: "" };
/// `IconSearch`.
pub const SEARCH: Glyph = Glyph { stroke: "M2.75 7a4.25 4.25 0 1 0 8.5 0a4.25 4.25 0 1 0 -8.5 0M10.25 10.25l3.5 3.5", fill: "" };
pub const ZOOM_IN: Glyph = Glyph { stroke: "M2.75 7a4.25 4.25 0 1 0 8.5 0a4.25 4.25 0 1 0 -8.5 0M10.25 10.25l3.5 3.5M7 5.25v3.5M5.25 7h3.5", fill: "" };
pub const ZOOM_OUT: Glyph = Glyph { stroke: "M2.75 7a4.25 4.25 0 1 0 8.5 0a4.25 4.25 0 1 0 -8.5 0M10.25 10.25l3.5 3.5M5.25 7h3.5", fill: "" };
/// `IconGlobe`.
pub const GLOBE: Glyph = Glyph { stroke: "M1.75 8a6.25 6.25 0 1 0 12.5 0a6.25 6.25 0 1 0 -12.5 0M1.75 8h12.5M8 1.75c1.75 1.9 2.5 3.9 2.5 6.25S9.75 12.35 8 14.25C6.25 12.35 5.5 10.35 5.5 8S6.25 3.65 8 1.75z", fill: "" };
/// `IconTool`.
pub const TOOL: Glyph = Glyph { stroke: "M9.75 2.25a3.25 3.25 0 00-3.4 4.4L2.25 10.75v3h3l4.1-4.1a3.25 3.25 0 004.4-3.4l-2 2-2-.5-.5-2z", fill: "" };
/// `IconAgents`.
pub const AGENTS: Glyph = Glyph { stroke: "M3.75 5a2.25 2.25 0 1 0 4.5 0a2.25 2.25 0 1 0 -4.5 0M1.75 13.5c.4-2.4 2.1-3.75 4.25-3.75s3.85 1.35 4.25 3.75M9.5 5.75a1.75 1.75 0 1 0 3.5 0a1.75 1.75 0 1 0 -3.5 0M11.5 9.6c1.6.2 2.5 1.3 2.75 3", fill: "" };
/// `IconSpark`.
pub const SPARK: Glyph = Glyph { stroke: "M8 1.75v3M8 11.25v3M1.75 8h3M11.25 8h3M3.6 3.6l2 2M10.4 10.4l2 2M12.4 3.6l-2 2M5.6 10.4l-2 2", fill: "" };
/// `IconStar`.
pub const STAR: Glyph = Glyph { stroke: "M8 1.9l1.85 3.85 4.2.55-3.1 2.95.8 4.2L8 11.4l-3.75 2.05.8-4.2-3.1-2.95 4.2-.55z", fill: "" };
/// `IconChevronUp`.
pub const CHEVRON_UP: Glyph = Glyph { stroke: "m4 10 4-4 4 4", fill: "" };
/// `IconChevronDown`.
pub const CHEVRON_DOWN: Glyph = Glyph { stroke: "M4 6l4 4 4-4", fill: "" };
/// `IconChevronRight`.
pub const CHEVRON_RIGHT: Glyph = Glyph { stroke: "M6 4l4 4-4 4", fill: "" };
/// `IconChevronLeft`.
pub const CHEVRON_LEFT: Glyph = Glyph { stroke: "M10 4l-4 4 4 4", fill: "" };
/// `IconCheck`.
pub const CHECK: Glyph = Glyph { stroke: "M3 8.5l3 3 7-7", fill: "" };
/// `IconCheckSquare`.
pub const CHECK_SQUARE: Glyph = Glyph { stroke: "M4.75 2.25h6.5a2.5 2.5 0 0 1 2.5 2.5v6.5a2.5 2.5 0 0 1 -2.5 2.5h-6.5a2.5 2.5 0 0 1 -2.5 -2.5v-6.5a2.5 2.5 0 0 1 2.5 -2.5zM5.25 8.25l1.9 1.9 3.6-4.4", fill: "" };
/// `IconX`.
pub const X: Glyph = Glyph { stroke: "M4 4l8 8M12 4l-8 8", fill: "" };
/// `IconEye`.
pub const EYE: Glyph = Glyph { stroke: "M1.75 8s2.25-4.25 6.25-4.25S14.25 8 14.25 8 12 12.25 8 12.25 1.75 8 1.75 8zM6.1 8a1.9 1.9 0 1 0 3.8 0a1.9 1.9 0 1 0 -3.8 0", fill: "" };
/// `IconEyeOff`.
pub const EYE_OFF: Glyph = Glyph { stroke: "M6.2 4c.57-.16 1.17-.25 1.8-.25 4 0 6.25 4.25 6.25 4.25a11 11 0 0 1-1.7 2.2M10.2 11.85c-.68.25-1.42.4-2.2.4C4 12.25 1.75 8 1.75 8a10.8 10.8 0 0 1 2.55-2.95M6.6 6.6a1.9 1.9 0 0 0 2.8 2.8M2.5 2.5l11 11", fill: "" };
/// `IconArrowUp`.
pub const ARROW_UP: Glyph = Glyph { stroke: "M8 13V3M3.75 7.25L8 3l4.25 4.25", fill: "" };
/// `IconArrowRight`.
pub const ARROW_RIGHT: Glyph = Glyph { stroke: "M3 8h10M8.75 3.75L13 8l-4.25 4.25", fill: "" };
/// `IconArrowLeft`.
pub const ARROW_LEFT: Glyph = Glyph { stroke: "M3 8 L13 8 M3 8 L7.25 12.25 M3 8 l7.25 3.75", fill: "" };
/// `IconDownload`.
pub const DOWNLOAD: Glyph = Glyph { stroke: "M8 2.75v7.5M4.75 7L8 10.25 11.25 7M3 13.25h10", fill: "" };
/// `IconStop`.
pub const STOP: Glyph = Glyph { stroke: "", fill: "M5.75 4.25h4.5a1.5 1.5 0 0 1 1.5 1.5v4.5a1.5 1.5 0 0 1 -1.5 1.5h-4.5a1.5 1.5 0 0 1 -1.5 -1.5v-4.5a1.5 1.5 0 0 1 1.5 -1.5z" };
/// `IconCopy`.
pub const COPY: Glyph = Glyph { stroke: "M7 5.25h5a1.75 1.75 0 0 1 1.75 1.75v5a1.75 1.75 0 0 1 -1.75 1.75h-5a1.75 1.75 0 0 1 -1.75 -1.75v-5a1.75 1.75 0 0 1 1.75 -1.75zM10.75 5.25V3.75a1.5 1.5 0 00-1.5-1.5h-5a1.5 1.5 0 00-1.5 1.5v5a1.5 1.5 0 001.5 1.5h1.5", fill: "" };
/// `IconSpeaker`.
pub const SPEAKER: Glyph = Glyph { stroke: "M2.75 6.25h2.5L8.25 3.5v9L5.25 9.75h-2.5zM10.75 6a2.75 2.75 0 010 4M12.25 4.25a5 5 0 010 7.5", fill: "" };
/// `IconWrap`.
pub const WRAP: Glyph = Glyph { stroke: "M3 4.5h10M3 8h5.5a2.5 2.5 0 0 1 2.5 2.5v1M8.75 9.75l2.25 1.75-2.25 1.75M3 13.25h5", fill: "" };
/// `IconPlay`.
pub const PLAY: Glyph = Glyph { stroke: "", fill: "M5.5 3.25L12.75 8l-7.25 4.75z" };
/// `IconMessagePlus`.
pub const MESSAGE_PLUS: Glyph = Glyph { stroke: "M13 3.5H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2v2.5L8.5 11.5H13a1 1 0 0 0 1-1v-6a1 1 0 0 0-1-1zM8 5.75v3.5M6.25 7.5h3.5", fill: "" };
/// `IconFork`.
pub const FORK: Glyph = Glyph { stroke: "M4.25 4.5v7M2.5 12.5a1.75 1.75 0 1 0 3.5 0a1.75 1.75 0 1 0 -3.5 0M10 4.5a1.75 1.75 0 1 0 3.5 0a1.75 1.75 0 1 0 -3.5 0M11.75 6.25a6.25 6.25 0 0 1-6.25 6.25", fill: "" };
/// `IconPin`.
pub const PIN: Glyph = Glyph { stroke: "M6 2h4M6.75 2v4.25L4.5 9h7L9.25 6.25V2M8 9v5", fill: "" };
/// `IconArchive`.
pub const ARCHIVE: Glyph = Glyph { stroke: "M2.75 2.75h10.5a0.75 0.75 0 0 1 0.75 0.75v1.5a0.75 0.75 0 0 1 -0.75 0.75h-10.5a0.75 0.75 0 0 1 -0.75 -0.75v-1.5a0.75 0.75 0 0 1 0.75 -0.75zM3 5.75v6.5a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1v-6.5M6.5 8.5h3", fill: "" };
/// `IconUndo`.
pub const UNDO: Glyph = Glyph { stroke: "M5.5 3.25 2.75 6l2.75 2.75M2.75 6h6.5a4 4 0 0 1 0 8h-2.5", fill: "" };
/// `IconReply`.
pub const REPLY: Glyph = Glyph { stroke: "M6 3.5 2.75 6.75 6 10M2.75 6.75h6.5a4 4 0 0 1 4 4v2", fill: "" };
/// `IconBranch`.
pub const BRANCH: Glyph = Glyph { stroke: "M3 3.5a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0 -3 0M3 12.5a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0 -3 0M10 5a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0 -3 0M4.5 5v6M11.5 6.5c0 3-7 2-7 4.5", fill: "" };
/// `IconClock`.
pub const CLOCK: Glyph = Glyph { stroke: "M2.25 8a5.75 5.75 0 1 0 11.5 0a5.75 5.75 0 1 0 -11.5 0M8 4.75V8l2.25 1.5", fill: "" };
/// `IconMenu`.
pub const MENU: Glyph = Glyph { stroke: "M2.5 4.5h11M2.5 8h11M2.5 11.5h11", fill: "" };
/// `IconMore`.
pub const MORE: Glyph = Glyph { stroke: "M2.6 8a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0M7.1 8a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0M11.6 8a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0", fill: "M2.6 8a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0M7.1 8a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0M11.6 8a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0" };
/// `IconGrip`.
pub const GRIP: Glyph = Glyph { stroke: "M5.1 4a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0M9.1 4a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0M5.1 8a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0M9.1 8a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0M5.1 12a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0M9.1 12a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0", fill: "M5.1 4a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0M9.1 4a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0M5.1 8a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0M9.1 8a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0M5.1 12a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0M9.1 12a0.9 0.9 0 1 0 1.8 0a0.9 0.9 0 1 0 -1.8 0" };
/// `IconWarning`.
pub const WARNING: Glyph = Glyph { stroke: "M8 2l6.25 11H1.75zM8 6.5v3M8 11.5v.01", fill: "" };
/// `IconShield`.
pub const SHIELD: Glyph = Glyph { stroke: "M8 1.75l5.25 2v4.1c0 3-2.2 5.3-5.25 6.4-3.05-1.1-5.25-3.4-5.25-6.4v-4.1z", fill: "" };
/// `IconInfo`.
pub const INFO: Glyph = Glyph { stroke: "M1.75 8a6.25 6.25 0 1 0 12.5 0a6.25 6.25 0 1 0 -12.5 0M8 7.25v4M8 4.75v.01", fill: "" };
/// `IconFolder`.
pub const FOLDER: Glyph = Glyph { stroke: "M1.75 4.25a1.5 1.5 0 011.5-1.5h3l1.5 1.75h5a1.5 1.5 0 011.5 1.5v6.25a1.5 1.5 0 01-1.5 1.5h-9.5a1.5 1.5 0 01-1.5-1.5z", fill: "" };
/// `IconDirenv`: direnv's official logo (Peter Waller, CC BY 4.0), the leaf that stands behind the folder and the folder.
pub const DIRENV_LEAF: Glyph = Glyph { stroke: "", fill: "M5.1 2.78c-0.71 0.65 -1.49 1.58 -0.29 2.89c1.2 1.3 2.19 0.6 2.9 -0.05c0.71 -0.65 1.38 -2.65 1.36 -3.87c-1.21 -0.13 -3.26 0.37 -3.97 1.03z" };
pub const DIRENV_FOLDER: Glyph = Glyph { stroke: "", fill: "M1.73 4.58v.96h-.48v8.68h13.5V5.54H5.59v-.96z" };
/// `IconRefresh`.
pub const REFRESH: Glyph = Glyph { stroke: "M13.25 8a5.25 5.25 0 11-1.6-3.77M13.25 2.75v3h-3", fill: "" };
/// `IconSettings`.
pub const SETTINGS: Glyph = Glyph { stroke: "M5.9 8a2.1 2.1 0 1 0 4.2 0a2.1 2.1 0 1 0 -4.2 0M8 1.6v1.6M8 12.8v1.6M14.4 8h-1.6M3.2 8H1.6M12.53 3.47l-1.13 1.13M4.6 11.4l-1.13 1.13M12.53 12.53l-1.13-1.13M4.6 4.6 3.47 3.47M3.4 8a4.6 4.6 0 1 0 9.2 0a4.6 4.6 0 1 0 -9.2 0", fill: "" };
/// `IconPalette`.
pub const PALETTE: Glyph = Glyph { stroke: "M8 1.75a6.25 6.25 0 0 0 0 12.5c.9 0 1.4-.55 1.4-1.25 0-.75-.6-1.05-.6-1.75 0-.75.6-1.25 1.4-1.25h1.55a2.5 2.5 0 0 0 2.5-2.5C14.25 4.3 11.45 1.75 8 1.75z", fill: "M4.2 7.2a0.7 0.7 0 1 0 1.4 0a0.7 0.7 0 1 0 -1.4 0M5.9 4.6a0.7 0.7 0 1 0 1.4 0a0.7 0.7 0 1 0 -1.4 0M9 4.6a0.7 0.7 0 1 0 1.4 0a0.7 0.7 0 1 0 -1.4 0" };
/// `IconSidebar`.
pub const SIDEBAR: Glyph = Glyph { stroke: "M3.5 2.75h9a1.75 1.75 0 0 1 1.75 1.75v7a1.75 1.75 0 0 1 -1.75 1.75h-9a1.75 1.75 0 0 1 -1.75 -1.75v-7a1.75 1.75 0 0 1 1.75 -1.75zM6 2.75v10.5M3.5 5.5h1M3.5 7.5h1", fill: "" };
/// `IconImage`.
pub const IMAGE: Glyph = Glyph { stroke: "M3.75 2.75h8.5a1.75 1.75 0 0 1 1.75 1.75v7a1.75 1.75 0 0 1 -1.75 1.75h-8.5a1.75 1.75 0 0 1 -1.75 -1.75v-7a1.75 1.75 0 0 1 1.75 -1.75zM4.65 6.25a1.1 1.1 0 1 0 2.2 0a1.1 1.1 0 1 0 -2.2 0M2.5 11.5l3.25-3 2.5 2.25 2-1.75 3.25 2.75", fill: "" };
/// `IconMic`.
pub const MIC: Glyph = Glyph { stroke: "M8 1.75h0a2.25 2.25 0 0 1 2.25 2.25v3.5a2.25 2.25 0 0 1 -2.25 2.25h-0a2.25 2.25 0 0 1 -2.25 -2.25v-3.5a2.25 2.25 0 0 1 2.25 -2.25zM3.75 7.75v.5a4.25 4.25 0 0 0 8.5 0v-.5M8 12.5v1.75m-2 0h4", fill: "" };
/// `IconScreen`.
pub const SCREEN: Glyph = Glyph { stroke: "M3.25 2.5h9.5a1.5 1.5 0 0 1 1.5 1.5v5.5a1.5 1.5 0 0 1 -1.5 1.5h-9.5a1.5 1.5 0 0 1 -1.5 -1.5v-5.5a1.5 1.5 0 0 1 1.5 -1.5zM6 14h4M8 11v3", fill: "" };
/// `IconPlus`.
pub const PLUS: Glyph = Glyph { stroke: "M8 3v10M3 8h10", fill: "" };
/// `IconStash`.
pub const STASH: Glyph = Glyph { stroke: "M2.5 9.5h3l1 1.5h3l1-1.5h3M2.5 9.5v3a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1v-3M8 2.5v5M5.75 5.25 8 7.5l2.25-2.25", fill: "" };
/// `IconLink`.
pub const LINK: Glyph = Glyph { stroke: "M6.75 9.25a2.5 2.5 0 0 0 3.5 0l2-2a2.5 2.5 0 0 0-3.5-3.5l-.75.75M9.25 6.75a2.5 2.5 0 0 0-3.5 0l-2 2a2.5 2.5 0 0 0 3.5 3.5l.75-.75", fill: "" };
/// `IconPlan`.
pub const PLAN: Glyph = Glyph { stroke: "M2.75 4.25 3.75 5.25l1.75-2M2.75 8.75l1 1 1.75-2M7.5 4.25h6M7.5 8.75h6M7.5 12.75h6M3 12.75h1.5", fill: "" };
/// `IconBraces`.
pub const BRACES: Glyph = Glyph { stroke: "M5.5 2.5H5a1.5 1.5 0 0 0-1.5 1.5v2.25L2.5 8l1 1.75V12A1.5 1.5 0 0 0 5 13.5h.5M10.5 2.5h.5A1.5 1.5 0 0 1 12.5 4v2.25L13.5 8l-1 1.75V12a1.5 1.5 0 0 1-1.5 1.5h-.5", fill: "" };
/// `IconGauge`.
pub const GAUGE: Glyph = Glyph { stroke: "M2.75 11.5a5.25 5.25 0 1 1 10.5 0M8 11.5l3-3.5", fill: "" };
/// `IconNewTab`.
pub const NEW_TAB: Glyph = Glyph { stroke: "M9.5 2.5h4v4M13.5 2.5 8 8M12 9.5v4H2.5V4h4", fill: "" };
/// `IconQueue`.
pub const QUEUE: Glyph = Glyph { stroke: "M2.5 4.5h11M2.5 8h7M2.5 11.5h5", fill: "" };
/// `IconSteer`.
pub const STEER: Glyph = Glyph { stroke: "M3 13c0-5 3-7.5 8.5-7.5M9 3l2.75 2.5L9 8", fill: "" };
/// `IconCircle`.
pub const CIRCLE: Glyph = Glyph { stroke: "M3.25 8a4.75 4.75 0 1 0 9.5 0a4.75 4.75 0 1 0 -9.5 0", fill: "" };
/// `IconSplit`.
pub const SPLIT: Glyph = Glyph { stroke: "M3.5 2.75h9a1.75 1.75 0 0 1 1.75 1.75v7a1.75 1.75 0 0 1 -1.75 1.75h-9a1.75 1.75 0 0 1 -1.75 -1.75v-7a1.75 1.75 0 0 1 1.75 -1.75zM8 2.75v10.5", fill: "" };
/// `IconSwap`.
pub const SWAP: Glyph = Glyph { stroke: "M2.5 5.5h10M10 3l2.5 2.5L10 8M13.5 10.5h-10M6 8l-2.5 2.5L6 13", fill: "" };
/// `IconChat`.
pub const CHAT: Glyph = Glyph { stroke: "M13 3.5H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2v2.5L8.5 11.5H13a1 1 0 0 0 1-1v-6a1 1 0 0 0-1-1z", fill: "" };
/// `IconDot`.
pub const DOT: Glyph = Glyph { stroke: "", fill: "M5.5 8a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0 -5 0" };
/// `RaySpinner`.
pub const RAYS: Glyph = Glyph { stroke: "M8 1.5v3M12.6 3.4l-2.1 2.1M14.5 8h-3M12.6 12.6l-2.1-2.1M8 14.5v-3M3.4 12.6l2.1-2.1M1.5 8h3M3.4 3.4l2.1 2.1", fill: "" };
/// `IconAlertCircle`.
pub const ALERT_CIRCLE: Glyph = Glyph { stroke: "M1.75 8a6.25 6.25 0 1 0 12.5 0a6.25 6.25 0 1 0 -12.5 0M8 4.75v4M8 11.2v.05", fill: "" };
/// `IconRooms`.
pub const ROOMS: Glyph = Glyph { stroke: "M2.5 3.5h11v9h-11zM5 7.5a1 1 0 1 0 0-2 1 1 0 0 0 0 2ZM11 7.5a1 1 0 1 0 0-2 1 1 0 0 0 0 2ZM3.5 10.5c.5-1.2 2.5-1.2 3 0M9.5 10.5c.5-1.2 2.5-1.2 3 0", fill: "" };
/// Expand to full: corner brackets with diagonal arrows leaving the centre.
pub const EXPAND: Glyph = Glyph { stroke: "M6.5 3H3v3.5M3 3l3.5 3.5M9.5 3H13v3.5M13 3L9.5 6.5M6.5 13H3v-3.5M3 13l3.5-3.5M9.5 13H13v-3.5M13 13l-3.5-3.5", fill: "" };
/// A desktop monitor on its stand, for Settings → Computers and a linked computer's mark. Rune draws it ahead of the web's
/// `IconMonitor`; when the web adds that icon, the generator's copy replaces this one.
pub const MONITOR: Glyph = Glyph { stroke: "M2.75 2.5h10.5a1 1 0 0 1 1 1v6.75a1 1 0 0 1 -1 1h-10.5a1 1 0 0 1 -1 -1v-6.75a1 1 0 0 1 1 -1zM6.5 11.25l-.5 2.5M9.5 11.25l.5 2.5M4.75 13.75h6.5", fill: "" };

/// The project-badge glyphs (`src/web/components/ProjectGlyph.tsx`), verbatim 16-unit strokes: one per kind the
/// server detects from a folder, plus the extra a person can pick. Prefixed `PGLYPH_` where the app's own icon
/// set already has a near namesake with a different stroke.
pub const PGLYPH_FOLDER: Glyph = Glyph { stroke: "M2.5 4.5a1 1 0 0 1 1-1h3l1.5 1.5h4.5a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1z", fill: "" };
/// Project glyph `nix` (a snowflake of six arms).
pub const PGLYPH_NIX: Glyph = Glyph { stroke: "M8 1.75v12.5M2.6 4.9l10.8 6.2M2.6 11.1l10.8-6.2M6.35 2.75 8 4.1l1.65-1.35M6.35 13.25 8 11.9l1.65 1.35M2.4 6.9l2.05-.75-.35-2.1M13.6 9.1l-2.05.75.35 2.1M2.4 9.1l2.05.75-.35 2.1M13.6 6.9l-2.05-.75.35-2.1", fill: "" };
/// Project glyph `home`.
pub const PGLYPH_HOME: Glyph = Glyph { stroke: "M2.5 7.5 8 3l5.5 4.5M4 6.5V13h8V6.5M6.75 13V9.5h2.5V13", fill: "" };
/// Project glyph `gear`.
pub const PGLYPH_GEAR: Glyph = Glyph { stroke: "M8 4.25a3.75 3.75 0 1 0 0 7.5 3.75 3.75 0 0 0 0-7.5M8 6.75a1.25 1.25 0 1 0 0 2.5 1.25 1.25 0 0 0 0-2.5M8 2v2.25M8 11.75V14M2 8h2.25M11.75 8H14M3.75 3.75l1.6 1.6M10.65 10.65l1.6 1.6M3.75 12.25l1.6-1.6M10.65 5.35l1.6-1.6", fill: "" };
/// Project glyph `python`.
pub const PGLYPH_PYTHON: Glyph = Glyph { stroke: "M8 2.25c-2.4 0-2.75 1-2.75 2V5.75h3v.75H4.25c-1.15 0-2 .9-2 2.5s.85 2.5 2 2.5h1v-1.6c0-1 .8-1.75 1.75-1.75h2.25c1 0 1.75-.8 1.75-1.75V4.25c0-1-.75-2-3-2ZM8 13.75c2.4 0 2.75-1 2.75-2v-1.5h-3V9.5h4c1.15 0 2-.9 2-2.5", fill: "" };
/// Project glyph `box`.
pub const PGLYPH_BOX: Glyph = Glyph { stroke: "M2.75 5 8 2.5 13.25 5v6L8 13.5 2.75 11zM2.75 5 8 7.5 13.25 5M8 7.5v6", fill: "" };
/// Project glyph `globe`.
pub const PGLYPH_GLOBE: Glyph = Glyph { stroke: "M8 2.25a5.75 5.75 0 1 0 0 11.5A5.75 5.75 0 0 0 8 2.25M2.25 8h11.5M8 2.25c1.75 1.6 2.6 3.5 2.6 5.75S9.75 12.15 8 13.75C6.25 12.15 5.4 10.25 5.4 8S6.25 3.85 8 2.25", fill: "" };
/// Project glyph `terminal`.
pub const PGLYPH_TERMINAL: Glyph = Glyph { stroke: "M2.5 3.5h11v9h-11zM5 6.5 7 8l-2 1.5M8.5 10H11", fill: "" };
/// Project glyph `book`.
pub const PGLYPH_BOOK: Glyph = Glyph { stroke: "M3 3.5h4a1.5 1.5 0 0 1 1 .4 1.5 1.5 0 0 1 1-.4h4v9H9a1 1 0 0 0-1 1 1 1 0 0 0-1-1H3zM8 3.9v9.6", fill: "" };
/// Project glyph `bot`.
pub const PGLYPH_BOT: Glyph = Glyph { stroke: "M3 5.5h10v7.5H3zM8 2.75V5.5M6 9h.01M10 9h.01M1.75 8.5v2M14.25 8.5v2", fill: "" };
/// Project glyph `pi`.
pub const PGLYPH_PI: Glyph = Glyph { stroke: "M3 4.75h10M6 4.75V13M10.25 4.75v6.75a1.5 1.5 0 0 0 2.25 1.3", fill: "" };
/// Project glyph `palette`.
pub const PGLYPH_PALETTE: Glyph = Glyph { stroke: "M8 2.25a5.75 5.75 0 0 0 0 11.5c.8 0 1.25-.55 1.25-1.15 0-.9-.75-1.1-.75-1.85 0-.6.5-1 1.1-1h1.65a2.5 2.5 0 0 0 2.5-2.5c0-2.75-2.6-5-5.75-5M5 7h.01M6.75 4.75h.01M9.5 4.75h.01", fill: "" };
/// Project glyph `database`.
pub const PGLYPH_DATABASE: Glyph = Glyph { stroke: "M8 2.5c2.9 0 5 .8 5 1.75v7.5c0 .95-2.1 1.75-5 1.75s-5-.8-5-1.75v-7.5C3 3.3 5.1 2.5 8 2.5ZM3 4.25c0 .95 2.1 1.75 5 1.75s5-.8 5-1.75M3 8c0 .95 2.1 1.75 5 1.75S13 8.95 13 8", fill: "" };
/// Project glyph `flask` (the badge set's stroke, not `IconFlask`'s).
pub const PGLYPH_FLASK: Glyph = Glyph { stroke: "M6.25 2.5h3.5M6.75 2.5v4L3.2 12.4A.75.75 0 0 0 3.85 13.5h8.3a.75.75 0 0 0 .65-1.1L9.25 6.5v-4M4.75 10h6.5", fill: "" };
/// Project glyph `spark` (the badge set's stroke, not `IconSpark`'s).
pub const PGLYPH_SPARK: Glyph = Glyph { stroke: "M8 2v3M8 11v3M2 8h3M11 8h3M3.75 3.75l2.1 2.1M10.15 10.15l2.1 2.1M3.75 12.25l2.1-2.1M10.15 5.85l2.1-2.1", fill: "" };
