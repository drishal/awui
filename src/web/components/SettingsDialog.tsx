// Settings: pairing and sign-out for this device, and the server's
// config.yml — including the theme and text size every device shares. The
// server section is editable from any signed-in device; a save is checked
// server-side the way startup checks the file (and refused if it would lock out
// the device making it), and what takes a restart says so, with a Restart
// button when systemd supervises.
//
// The dialog is two panes: a rail of sections with a search field over it, and
// the one section that is open, scrolling on its own under a Save bar that
// stays put. Every section stays mounted while another is shown, so the form
// keeps one draft and one Save: switching sections never drops an edit. On a
// phone the same two panes become a list and a detail: the rail, then the
// section with a way back.
import { useEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent } from "react";
import { flushSync } from "react-dom";
import type { AcpAgentPatch, AcpAgentProbe, AcpAgentSettings, AgentProfilePatch, AgentProfileSettings, Bootstrap, ChatWidth, Density, FallbackSettings as FallbackValues, FollowupMode, HarnessInstanceSettings, HarnessLaunchSettings, HarnessStatus, ModelInfo, NormalizerBackend, NormalizerProbe, NormalizerStatus, RestartSetting, ServerSettings, ServerSettingsValues, SettingsPatch, SidebarStyle, StatusPlace, ThemeChoice, ThemeList, ToolStyle, UiFont } from "../../shared/protocol.js";
import { asHarnessId, fallbacksSchema } from "../../shared/protocol.js";
import { launchChanged, launchDraftOf, launchIssue, launchPatchOf, type LaunchDraft } from "../launch-draft.js";
import { instanceLaunchDraft, instancesIssue } from "../instance-draft.js";
import { InstanceList } from "./InstanceList.js";
import { api, errorText } from "../api.js";
import { Dialog } from "./Dialog.js";
import { FormRow } from "./FormRow.js";
import { DelegationModelList } from "./DelegationModelList.js";
import { RoleList, type RoleUndo } from "./RoleList.js";
import { roleDraftOf, roleIssue, rolesChanged, rolesPatchOf, type RoleDraft } from "../role-draft.js";
import { Segmented } from "./Segmented.js";
import { Select } from "./Select.js";
import { SlidingIndicator } from "./SlidingIndicator.js";
import { SaveButton, type SaveFace } from "./SaveButton.js";
import { Switch } from "./Switch.js";
import { TEXT_SCALES } from "./Sidebar.js";
import { useOpenChatsPlace, type OpenChatsPlace } from "../open-chats.js";
import { useUnifiedNavigation } from "../unified-navigation.js";
import { IconPlus, IconRefresh, IconX } from "../icons.js";
import { arrangeHarnesses, setHarnessOn } from "../agent-order.js";
import { FallbackSettings } from "./FallbackSettings.js";
import { AgentList } from "./AgentList.js";
import { ComputersPanel } from "./ComputersPanel.js";
import { InvitationsPanel } from "./InvitationsPanel.js";
import { ConnectorsPanel } from "./ConnectorsPanel.js";
import type { NotifyState } from "../notify.js";
import { chime, chimeOn, setChime } from "../attention.js";
import { fluidEffectsOn, setFluidEffects } from "../capillary.js";
import { viewTransition } from "../morph.js";
import { matchSettings, type SettingsSectionText } from "../settings-search.js";
import { load as loadStored, save as saveStored } from "../storage.js";
import { AcpAgentsSection } from "./AcpAgentsSection.js";
import { acpRowToPatch, settingsToAcpRow, patchToAcpRow, type AcpAgentRow } from "../acp-agent-rows.js";
import { ThemeLibrary } from "./ThemeLibrary.js";
import { schemeKey } from "../themes.js";
import { removeHarnessIcon, uploadHarnessIcon } from "../harness-icon-upload.js";
import { ModelPicker } from "./ModelPicker.js";
import { MemorySettings } from "./MemorySettings.js";

/** How long the Save button keeps a successful save on its face before settling back to the idle button. */
const SAVE_FACE_MS = 1000;
const NOTIFY_NOTE: Record<NotifyState["mode"], string> = {
  off: "When a run finishes, fails, or asks for an answer.",
  push: "On, even with this page closed.",
  page: "On while this page stays open in the background.",
  blocked: "Blocked in the browser's site settings for this address; allow them there first.",
  unsupported: "This browser cannot show notifications.",
};

const RESTART_LABEL: Record<RestartSetting, string> = {
  port: "port",
  host: "listening address",
  username: "username",
  password: "password",
  workspaceRoots: "workspace roots",
  allowedHosts: "allowed hosts",
  allowedTailscaleUsers: "Tailscale users",
  acpAgents: "ACP agents",
  harnessLaunch: "agent commands and environments",
  harnessInstances: "agent instances",
};

/** The dialog's sections, in the order they are read: the rail's list and the pane's headings. */
import type { VoiceMode, VoiceProvider } from "../../shared/protocol.js";

const SECTIONS = [
  { id: "device", label: "This device" },
  { id: "look", label: "Appearance" },
  { id: "layout", label: "Layout" },
  { id: "normalizer", label: "Tool cards" },
  { id: "memory", label: "Memory" },
  { id: "voice", label: "Voice" },
  { id: "agents", label: "Agents" },
  { id: "fallbacks", label: "Fallbacks" },
  { id: "acp", label: "ACP agents" },
  { id: "connectors", label: "Connectors" },
  { id: "desktop", label: "Desktop app" },
  { id: "network", label: "Network and sign-in" },
  { id: "computers", label: "Computers" },
  { id: "access", label: "Folders and access" },
  { id: "invites", label: "Invitations" },
  { id: "awui", label: "Awui harness" },
] as const;

type SectionId = (typeof SECTIONS)[number]["id"];

const isSection = (id: string | undefined): id is SectionId => SECTIONS.some((s) => s.id === id);

/** The section this browser opened Settings on last; a section a deep link names wins over it. */
const LAST_SECTION = "settingsSection";

/** The section to open on: the one a link named, else the one this browser used last, else the first. */
function openingSection(section: string | undefined): SectionId {
  if (isSection(section)) return section;
  const last = loadStored<string>(LAST_SECTION, "");
  return isSection(last) ? last : "device";
}

const lines = (text: string) =>
  text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);

/** A provider row as the awui dialog edits it (apiKey stays blank to keep the stored one). */
interface AwuiProviderRow {
  name: string;
  baseUrl: string;
  api: string;
  apiKey: string;
  /** The stored key, redacted server-side to a flag; blank in the form means "keep it". */
  hadKey: boolean;
}

interface AwuiSettingsState {
  rows: AwuiProviderRow[];
  /** The share checkbox as the user has it now. */
  shareAuth: boolean;
  /** What the server had when the section loaded; the toggle is sent only when the two differ. */
  loadedShareAuth: boolean;
  /** A ~/.pi/agent/auth.json exists, so sharing is offered rather than only explained. */
  piLogin: boolean;
  busy: boolean;
  error: string | null;
  saved: boolean;
}

interface AwuiSettingsResponse {
  providers: Record<string, { baseUrl: string; api: string; hasApiKey: boolean; modelOverrides?: Record<string, unknown> }>;
  shareAuth: boolean;
  piLogin: boolean;
}

function draftAwui(c: AwuiSettingsResponse): AwuiSettingsState {
  return {
    rows: Object.entries(c.providers).map(([name, p]) => ({ name, baseUrl: p.baseUrl, api: p.api, apiKey: "", hadKey: p.hasApiKey })),
    shareAuth: c.shareAuth,
    loadedShareAuth: c.shareAuth,
    piLogin: c.piLogin,
    busy: false,
    error: null,
    saved: false,
  };
}

const SCALE_MIN = TEXT_SCALES[0]?.[1] ?? 0.85;
const SCALE_MAX = TEXT_SCALES[TEXT_SCALES.length - 1]?.[1] ?? 1.35;


/**
 * One shared agent profile as the form holds it: a named seat (harness, model,
 * thinking level, permission mode, note) every room and delegation can use.
 */
interface AgentProfileRow {
  name: string;
  harness: string;
  model: string;
  thinking: string;
  permissionMode: string;
  note: string;
}

function agentProfileRowsOf(profiles: AgentProfileSettings[]): AgentProfileRow[] {
  return profiles.map((p) => ({ name: p.name, harness: p.harness, model: p.model ?? "", thinking: p.thinking ?? "", permissionMode: p.permissionMode ?? "", note: p.note ?? "" }));
}

/** The list as the dialog saves it: an empty field is the harness's own default, said as null. */
function agentProfilePatchOf(rows: AgentProfileRow[]): AgentProfilePatch[] {
  return rows.map((row) => ({
    name: row.name.trim(),
    harness: row.harness.trim(),
    ...(row.model.trim() ? { model: row.model.trim() } : {}),
    ...(row.thinking.trim() ? { thinking: row.thinking.trim() } : {}),
    ...(row.permissionMode.trim() ? { permissionMode: row.permissionMode.trim() } : {}),
    ...(row.note.trim() ? { note: row.note.trim() } : {}),
  }));
}


/** The form's working copy: lists as one entry per line, the password as a write-only field. */
interface Draft {
  port: string;
  host: ServerSettingsValues["host"];
  username: string;
  password: string;
  removePassword: boolean;
  workspaceRoots: string;
  allowedHosts: string;
  allowedTailscaleUsers: string;
  theme: ThemeChoice | "";
  /** The scheme `base16` uses: a library id, or null for theme.yml. */
  themeScheme: string | null;
  textScale: number;
  chatWidth: ChatWidth;
  density: Density;
  sidebarStyle: SidebarStyle;
  toolStyle: ToolStyle;
  statusPlace: StatusPlace;
  followupMode: FollowupMode;
  autoResume: boolean;
  promptSuggestions: boolean;
  modelScores: boolean;
  font: UiFont;
  autocollapseSidebar: boolean;
  showStatusBar: boolean;
  herdr: boolean;
  orchestrationEnabled: boolean;
  orchestrationAllowedModels: string[];
  orchestrationDeniedModels: string[];
  orchestrationRoles: RoleDraft[];
  desktopBackground: boolean;
  /** config.yml's `harnesses.acp` entries as the form edits them (args and env one per line). */
  acpAgents: AcpAgentRow[];
  /** config.yml's `agent_profiles` entries as the form edits them. */
  agentProfiles: AgentProfileRow[];
  fallbacks: FallbackValues;
  /** config.yml's `harnesses.order` (empty: never arranged) and `harnesses.disabled`. */
  harnessOrder: string[];
  harnessesOff: string[];
  harnessCheckMinutes: string;
  /** Each built-in harness's launch (command, arguments, variables), then each instance's, by id. */
  harnessLaunch: Record<string, LaunchDraft>;
  /** config.yml's instances, in order (a new one's launch starts in `harnessLaunch` with its folder). */
  harnessInstances: HarnessInstanceSettings[];
  /** Model-assisted tool cards (config.yml's `normalizer:`): numbers as typed, keys write-only. */
  normalizerEnabled: boolean;
  normalizerBackend: NormalizerBackend;
  normalizerEndpoint: string;
  normalizerJevBaseUrl: string;
  normalizerJevModel: string;
  normalizerCloudflareAccountId: string;
  normalizerDecisionModel: string;
  normalizerAgentHarness: string;
  normalizerAgentModel: string;
  normalizerApiBaseUrl: string;
  normalizerApiModel: string;
  normalizerApiKey: string;
  normalizerLiveProgress: boolean;
  normalizerRequestsPerHour: string;
  normalizerMinChoiceProbability: string;
  normalizerMinNoul: string;
  normalizerTimeoutMs: string;
  normalizerCache: boolean;
  normalizerAllowFreeText: boolean;
  normalizerJevApiKey: string;
  normalizerCommandCodeApiKey: string;
  normalizerCloudflareApiToken: string;
  voiceProvider: VoiceProvider | "";
  voiceEndpoint: string;
  voiceModel: string;
  voiceSpeakModel: string;
  voiceSpeakVoice: string;
  voiceWhisperModel: string;
  voiceLanguage: string;
  voiceShortcutMode: VoiceMode;
  voiceApiKey: string;
  memoryEnabled: boolean;
  memoryDir: string;
}

/** The font tokens.css ships as the default (public/fonts), named where the Font setting offers it. */
const BUNDLED_FONT = "Inter";

/** A new instance's launch compares against this: nothing is saved for it yet. */
const NOTHING_SAVED: Pick<HarnessLaunchSettings, "command" | "args" | "envNames"> = { command: "", args: [], envNames: [] };

function draftOf(v: ServerSettingsValues): Draft {
  return {
    port: String(v.port),
    host: v.host,
    username: v.username,
    password: "",
    removePassword: false,
    workspaceRoots: v.workspaceRoots.join("\n"),
    allowedHosts: v.allowedHosts.join("\n"),
    allowedTailscaleUsers: v.allowedTailscaleUsers.join("\n"),
    theme: v.theme ?? "",
    themeScheme: v.themeScheme,
    textScale: v.textScale ?? 1,
    chatWidth: v.chatWidth ?? "comfortable",
    density: v.density ?? "comfortable",
    sidebarStyle: v.sidebarStyle ?? "separated",
    toolStyle: v.toolStyle ?? "cards",
    statusPlace: v.statusPlace ?? "auto",
    followupMode: v.followupMode ?? "steer",
    autoResume: v.autoResume ?? true,
    promptSuggestions: v.promptSuggestions ?? false,
    modelScores: v.modelScores ?? false,
    font: v.font ?? "bundled",
    autocollapseSidebar: v.autocollapseSidebar,
    showStatusBar: v.showStatusBar,
    herdr: v.herdr,
    orchestrationEnabled: v.orchestrationEnabled,
    orchestrationAllowedModels: [...v.orchestrationAllowedModels],
    orchestrationDeniedModels: [...v.orchestrationDeniedModels],
    memoryEnabled: v.memoryEnabled,
    memoryDir: v.memoryDir,
    orchestrationRoles: v.orchestrationRoles.map(roleDraftOf),
    desktopBackground: v.desktopBackground,
    acpAgents: v.acpAgents.map(settingsToAcpRow),
    agentProfiles: agentProfileRowsOf(v.agentProfiles),
    fallbacks: v.fallbacks ?? fallbacksSchema.parse({}),
    harnessOrder: v.harnessOrder ?? [],
    harnessesOff: v.harnessesOff ?? [],
    harnessCheckMinutes: String(v.harnessCheckMinutes ?? 0),
    harnessLaunch: Object.fromEntries((v.harnessLaunch ?? []).map((s) => [s.id, launchDraftOf(s)])),
    harnessInstances: v.harnessInstances ?? [],
    voiceProvider: v.voiceProvider ?? "",
    voiceEndpoint: v.voiceEndpoint ?? "",
    voiceModel: v.voiceModel ?? "",
    voiceSpeakModel: v.voiceSpeakModel ?? "",
    voiceSpeakVoice: v.voiceSpeakVoice ?? "alloy",
    voiceWhisperModel: v.voiceWhisperModel ?? "",
    voiceLanguage: v.voiceLanguage ?? "auto",
    voiceShortcutMode: v.voiceShortcutMode ?? "hold",
    voiceApiKey: "",
    normalizerEnabled: v.normalizerEnabled,
    normalizerBackend: v.normalizerBackend,
    normalizerEndpoint: v.normalizerEndpoint,
    normalizerJevBaseUrl: v.normalizerJevBaseUrl,
    normalizerJevModel: v.normalizerJevModel,
    normalizerCloudflareAccountId: v.normalizerCloudflareAccountId,
    normalizerDecisionModel: v.normalizerDecisionModel,
    normalizerAgentHarness: v.normalizerAgentHarness,
    normalizerAgentModel: v.normalizerAgentModel,
    normalizerApiBaseUrl: v.normalizerApiBaseUrl,
    normalizerApiModel: v.normalizerApiModel,
    normalizerApiKey: "",
    normalizerLiveProgress: v.normalizerLiveProgress,
    normalizerRequestsPerHour: String(v.normalizerRequestsPerHour),
    normalizerMinChoiceProbability: String(v.normalizerMinChoiceProbability),
    normalizerMinNoul: String(v.normalizerMinNoul),
    normalizerTimeoutMs: v.normalizerTimeoutMs === null ? "" : String(v.normalizerTimeoutMs),
    normalizerCache: v.normalizerCache,
    normalizerAllowFreeText: v.normalizerAllowFreeText,
    normalizerJevApiKey: "",
    normalizerCommandCodeApiKey: "",
    normalizerCloudflareApiToken: "",
  };
}

/** Only what the form changed, so a save never rewrites a setting nobody touched. */
function patchOf(d: Draft, v: ServerSettingsValues): SettingsPatch {
  const p: SettingsPatch = {};
  const port = Number(d.port);
  if (d.port.trim() !== String(v.port)) p.port = port;
  if (d.host !== v.host) p.host = d.host;
  if (d.username.trim() !== v.username) p.username = d.username.trim();
  if (d.removePassword) p.password = null;
  else if (d.password) p.password = d.password;
  const same = (a: string[], b: string[]) => a.length === b.length && a.every((x, i) => x === b[i]);
  if (!same(lines(d.workspaceRoots), v.workspaceRoots)) p.workspaceRoots = lines(d.workspaceRoots);
  if (!same(lines(d.allowedHosts), v.allowedHosts)) p.allowedHosts = lines(d.allowedHosts);
  if (!same(lines(d.allowedTailscaleUsers), v.allowedTailscaleUsers)) p.allowedTailscaleUsers = lines(d.allowedTailscaleUsers);
  if ((d.theme || null) !== v.theme) p.theme = d.theme || null;
  if (d.themeScheme !== v.themeScheme) p.themeScheme = d.themeScheme;
  if (d.textScale !== (v.textScale ?? 1)) p.textScale = d.textScale;
  // Comfortable is the default: saved as no setting at all.
  const width = d.chatWidth === "comfortable" ? null : d.chatWidth;
  if (width !== v.chatWidth) p.chatWidth = width;
  const density = d.density === "comfortable" ? null : d.density;
  if (density !== v.density) p.density = density;
  // Separated is the default: saved as no setting at all.
  const sidebarStyle = d.sidebarStyle === "separated" ? null : d.sidebarStyle;
  if (sidebarStyle !== v.sidebarStyle) p.sidebarStyle = sidebarStyle;
  // Cards are the default: saved as no setting at all.
  const toolStyle = d.toolStyle === "cards" ? null : d.toolStyle;
  if (toolStyle !== v.toolStyle) p.toolStyle = toolStyle;
  // Automatic is the default: saved as no setting at all.
  const statusPlace = d.statusPlace === "auto" ? null : d.statusPlace;
  if (statusPlace !== v.statusPlace) p.statusPlace = statusPlace;
  if (d.followupMode !== (v.followupMode ?? "steer")) p.followupMode = d.followupMode;
  if (d.autoResume !== (v.autoResume ?? true)) p.autoResume = d.autoResume;
  if (d.promptSuggestions !== (v.promptSuggestions ?? false)) p.promptSuggestions = d.promptSuggestions;
  if (d.modelScores !== (v.modelScores ?? false)) p.modelScores = d.modelScores;
  // The bundled font is the default: saved as no setting at all.
  const font = d.font === "bundled" ? null : d.font;
  if (font !== v.font) p.font = font;
  if (d.autocollapseSidebar !== v.autocollapseSidebar) p.autocollapseSidebar = d.autocollapseSidebar;
  if (d.showStatusBar !== v.showStatusBar) p.showStatusBar = d.showStatusBar;
  if (d.herdr !== v.herdr) p.herdr = d.herdr;
  if (d.orchestrationEnabled !== v.orchestrationEnabled) p.orchestrationEnabled = d.orchestrationEnabled;
  if (!same(d.orchestrationAllowedModels, v.orchestrationAllowedModels)) p.orchestrationAllowedModels = [...d.orchestrationAllowedModels];
  if (!same(d.orchestrationDeniedModels, v.orchestrationDeniedModels)) p.orchestrationDeniedModels = [...d.orchestrationDeniedModels];
  if (rolesChanged(d.orchestrationRoles, v.orchestrationRoles)) {
    p.orchestrationRoles = rolesPatchOf(d.orchestrationRoles, v.orchestrationRoles);
    p.orchestrationRolesBase = v.orchestrationRoles;
  }
  if (d.desktopBackground !== v.desktopBackground) p.desktopBackground = d.desktopBackground;
  // ACP agents compare as the form holds them: the argument and env lines are its own spelling.
  if (JSON.stringify(d.acpAgents) !== JSON.stringify(v.acpAgents.map(settingsToAcpRow))) p.acpAgents = d.acpAgents.map(acpRowToPatch);
  // Shared agent profiles compare the same way: the form's empty fields are its own spelling.
  if (JSON.stringify(d.agentProfiles) !== JSON.stringify(agentProfileRowsOf(v.agentProfiles))) p.agentProfiles = agentProfilePatchOf(d.agentProfiles);
  const fallbacks = fallbacksSchema.safeParse(d.fallbacks);
  if (fallbacks.success && JSON.stringify(fallbacks.data) !== JSON.stringify(v.fallbacks ?? fallbacksSchema.parse({}))) p.fallbacks = fallbacks.data;
  if (!same(d.harnessOrder, v.harnessOrder ?? [])) p.harnessOrder = d.harnessOrder;
  if (!same(d.harnessesOff, v.harnessesOff ?? [])) p.harnessesOff = d.harnessesOff;
  const every = d.harnessCheckMinutes.trim() === "" ? 0 : Number(d.harnessCheckMinutes);
  if (every !== (v.harnessCheckMinutes ?? 0)) p.harnessCheckMinutes = every;
  // Instances first (the server applies them before any launch, so a new one's folder lands in its own entry).
  const instances = d.harnessInstances.map((row) => ({ ...row, name: row.name.trim() }));
  if (JSON.stringify(instances) !== JSON.stringify(v.harnessInstances ?? [])) p.harnessInstances = instances;
  // Only the harnesses whose launch changed are sent: each one sent is its whole entry, and only this machine may send one.
  // A new instance compares against nothing saved; a removed one sends nothing (its launch goes with it).
  const saved = new Map((v.harnessLaunch ?? []).map((s) => [s.id, s]));
  const kept = new Set(d.harnessInstances.map((row) => row.id));
  const wasInstance = new Set((v.harnessInstances ?? []).map((row) => row.id));
  const launches = Object.entries(d.harnessLaunch).flatMap(([id, draft]) => {
    if (wasInstance.has(id) && !kept.has(id)) return [];
    const s = saved.get(id) ?? (kept.has(id) ? NOTHING_SAVED : null);
    return s && launchChanged(draft, s) ? [launchPatchOf(id, draft)] : [];
  });
  if (launches.length > 0) p.harnessLaunch = launches;
  if (d.voiceProvider !== (v.voiceProvider ?? "")) p.voiceProvider = d.voiceProvider || null;
  if (d.voiceEndpoint.trim() !== (v.voiceEndpoint ?? "")) p.voiceEndpoint = d.voiceEndpoint.trim();
  if (d.voiceModel.trim() !== (v.voiceModel ?? "")) p.voiceModel = d.voiceModel.trim();
  if (d.voiceSpeakModel.trim() !== (v.voiceSpeakModel ?? "")) p.voiceSpeakModel = d.voiceSpeakModel.trim();
  if ((d.voiceSpeakVoice.trim() || "alloy") !== (v.voiceSpeakVoice ?? "alloy")) p.voiceSpeakVoice = d.voiceSpeakVoice.trim() || "alloy";
  if (d.voiceWhisperModel.trim() !== (v.voiceWhisperModel ?? "")) p.voiceWhisperModel = d.voiceWhisperModel.trim();
  if ((d.voiceLanguage.trim() || "auto") !== (v.voiceLanguage ?? "auto")) p.voiceLanguage = d.voiceLanguage.trim() || "auto";
  if (d.voiceShortcutMode !== (v.voiceShortcutMode ?? "hold")) p.voiceShortcutMode = d.voiceShortcutMode;
  if (d.voiceApiKey.trim()) p.voiceApiKey = d.voiceApiKey.trim();
  if (d.normalizerEnabled !== v.normalizerEnabled) p.normalizerEnabled = d.normalizerEnabled;
  if (d.normalizerBackend !== v.normalizerBackend) p.normalizerBackend = d.normalizerBackend;
  if (d.normalizerEndpoint.trim() !== v.normalizerEndpoint) p.normalizerEndpoint = d.normalizerEndpoint.trim();
  if (d.normalizerJevBaseUrl.trim() !== v.normalizerJevBaseUrl) p.normalizerJevBaseUrl = d.normalizerJevBaseUrl.trim();
  if (d.normalizerJevModel.trim() !== v.normalizerJevModel) p.normalizerJevModel = d.normalizerJevModel.trim();
  if (d.normalizerCloudflareAccountId.trim() !== v.normalizerCloudflareAccountId) p.normalizerCloudflareAccountId = d.normalizerCloudflareAccountId.trim();
  if (d.normalizerDecisionModel.trim() !== v.normalizerDecisionModel) p.normalizerDecisionModel = d.normalizerDecisionModel.trim();
  if (d.normalizerAgentHarness !== v.normalizerAgentHarness) p.normalizerAgentHarness = d.normalizerAgentHarness;
  if (d.normalizerAgentModel !== v.normalizerAgentModel) p.normalizerAgentModel = d.normalizerAgentModel;
  if (d.normalizerApiBaseUrl.trim() !== v.normalizerApiBaseUrl) p.normalizerApiBaseUrl = d.normalizerApiBaseUrl.trim();
  if (d.normalizerApiModel.trim() !== v.normalizerApiModel) p.normalizerApiModel = d.normalizerApiModel.trim();
  if (d.normalizerApiKey) p.normalizerApiKey = d.normalizerApiKey;
  if (d.normalizerLiveProgress !== v.normalizerLiveProgress) p.normalizerLiveProgress = d.normalizerLiveProgress;
  const perHour = Number(d.normalizerRequestsPerHour);
  if (perHour !== v.normalizerRequestsPerHour) p.normalizerRequestsPerHour = perHour;
  const minChoice = Number(d.normalizerMinChoiceProbability);
  if (minChoice !== v.normalizerMinChoiceProbability) p.normalizerMinChoiceProbability = minChoice;
  const minNoul = Number(d.normalizerMinNoul);
  if (minNoul !== v.normalizerMinNoul) p.normalizerMinNoul = minNoul;
  // An empty timeout is each backend's own default, saved as no key at all.
  const timeout = d.normalizerTimeoutMs.trim() === "" ? null : Number(d.normalizerTimeoutMs);
  if (timeout !== v.normalizerTimeoutMs) p.normalizerTimeoutMs = timeout;
  if (d.normalizerCache !== v.normalizerCache) p.normalizerCache = d.normalizerCache;
  if (d.normalizerAllowFreeText !== v.normalizerAllowFreeText) p.normalizerAllowFreeText = d.normalizerAllowFreeText;
  // Write-only keys: blank keeps the stored one, and "-" is how the dialog asks for it to be cleared.
  if (d.normalizerJevApiKey) p.normalizerJevApiKey = d.normalizerJevApiKey;
  if (d.normalizerCommandCodeApiKey) p.normalizerCommandCodeApiKey = d.normalizerCommandCodeApiKey;
  if (d.normalizerCloudflareApiToken) p.normalizerCloudflareApiToken = d.normalizerCloudflareApiToken;
  if (d.memoryEnabled !== v.memoryEnabled) p.memoryEnabled = d.memoryEnabled;
  if (d.memoryDir.trim() !== v.memoryDir) p.memoryDir = d.memoryDir.trim();
  return p;
}

/** Where the reading comes from, as the picker lists it: the models a person already has first. */
const NORMALIZER_SOURCES: Array<{ value: NormalizerBackend; label: string; hint: string }> = [
  { value: "chat", label: "This chat's model", hint: "nothing to set up" },
  { value: "agent", label: "Another agent", hint: "one model for every chat" },
  { value: "openai-api", label: "OpenAI-compatible API", hint: "local or hosted" },
  { value: "local-clef-flash", label: "Your own decision server", hint: "decision service" },
  { value: "command-code-jev", label: "Command Code", hint: "decision service" },
  { value: "jev", label: "Jev", hint: "decision service" },
  { value: "workers-ai-clef-flash", label: "Cloudflare Workers AI", hint: "decision service" },
];

/** Who sees a tool's output with each source, in one sentence, under the picker. */
const NORMALIZER_EGRESS: Record<NormalizerBackend, string> = {
  chat: "Asks the model the chat is using, in a short hidden read-only chat. The output goes only to the provider that chat already uses.",
  agent: "Asks one agent and model you pick, for every chat: a small, cheap model is enough. The output goes to that agent's provider.",
  "openai-api": "Asks any server with a /chat/completions endpoint: your own llama.cpp, Ollama, LM Studio or vLLM, or a hosted provider. The output goes there.",
  "local-clef-flash": "Asks the decision server at your own address. The output goes to that address only.",
  "command-code-jev": "Asks Jev through Command Code's Provider API, which passes the output to TypeSafe and has no zero-data-retention option for it.",
  jev: "Asks Jev at TypeSafe, or at the proxy you set.",
  "workers-ai-clef-flash": "Asks a decision model hosted on Cloudflare Workers AI.",
};

/** The Test's one line: what came back, in the fewest words that say whether it worked. */
function probeLine(probe: NormalizerProbe): string {
  if (!probe.ok) return `✗ ${probe.error ?? "no answer"}`;
  const took = probe.latencyMs >= 1000 ? `${(probe.latencyMs / 1000).toFixed(1)} s` : `${probe.latencyMs} ms`;
  return ["✓", ...(probe.model ? [`${probe.model} ·`] : []), took, ...(probe.inputTokens ? [`· ${probe.inputTokens} input tokens`] : []), `· read: ${probe.answersSeen.join(", ") || "nothing"}`].join(" ");
}

/** What the chosen source still needs before it can be turned on; null when it is ready. */
function normalizerMissing(d: Draft): string | null {
  if (d.normalizerBackend === "local-clef-flash" && !d.normalizerEndpoint.trim()) return "Set your decision server's address first.";
  if (d.normalizerBackend === "agent" && !d.normalizerAgentHarness) return "Pick an agent first.";
  if (d.normalizerBackend === "openai-api" && !(d.normalizerApiBaseUrl.trim() && d.normalizerApiModel.trim())) return "Set the API's address and model first.";
  return null;
}

/** The counters under the Test button, empty until it has run once. */
function statusLine(status: NormalizerStatus | null): string {
  if (!status) return "";
  const bits = [`${status.decisions} ${status.decisions === 1 ? "row" : "rows"} read since the server started`];
  if (status.cacheHits + status.cacheMisses > 0) bits.push(`${status.cacheHits} answers remembered, ${status.cacheMisses} asked`, `${status.spentInputTokens} input tokens`);
  if (status.lastError) bits.push(`last error: ${status.lastError}`);
  return bits.join(" · ");
}

/** A write-only key: whether one is stored, and a field that replaces it. */
function SecretRow({ row, label, set, note = "", value, disabled, onChange }: { row: string; label: string; set: boolean; note?: string; value: string; disabled: boolean; onChange: (value: string) => void }) {
  return (
    <FormRow row={row} label={label} desc={`${set ? "Set: type a new one to replace it, or - to clear it." : "Kept in config.yml, readable only by you, and never shown again."}${note ? ` ${note}` : ""}`}>
      <input className="input" type="password" aria-label={label} autoComplete="new-password" placeholder={set ? "Set (type to change)" : "Not set"} value={value} disabled={disabled} onChange={(e) => onChange(e.target.value)} />
    </FormRow>
  );
}

/** The agent that reads tool cards for every chat, and its model from that agent's own list. */
function CardReaderPicker({ harnesses, workspaceId, harness, model, disabled, onChange }: { harnesses: HarnessStatus[]; workspaceId: string | null; harness: string; model: string; disabled: boolean; onChange: (harness: string, model: string) => void }) {
  const [catalog, setCatalog] = useState<{ harness: string; models: ModelInfo[]; error?: string } | null>(null);
  const load = async () => {
    if (!harness || !workspaceId) return;
    try {
      const { models } = await api<{ models: ModelInfo[] }>(`/api/harnesses/${encodeURIComponent(harness)}/models?workspaceId=${encodeURIComponent(workspaceId)}`);
      setCatalog({ harness, models });
    } catch (e) {
      setCatalog({ harness, models: [], error: errorText(e) });
    }
  };
  useEffect(() => void load(), [harness, workspaceId]);
  const current = catalog?.harness === harness ? catalog : null;
  // A saved agent that is off now stays listed, so the row says what is stored.
  const options = harnesses.filter((h) => h.capabilities.supportsReadOnlyOpen === true || h.id === harness).map((h) => ({ value: h.id as string, label: h.displayName, ...(h.available ? {} : { hint: h.reason ?? "not available" }) }));
  if (harness && !options.some((o) => o.value === harness)) options.push({ value: harness, label: harness, hint: "not available" });
  return (
    <>
      <Select label="Tool card agent" value={harness} placeholder="Pick an agent" options={options} disabled={disabled} onChange={(next) => onChange(next, next === harness ? model : "")} />
      <span className="card-reader-model">
        <ModelPicker
          models={current?.models ?? []}
          current={model || null}
          harnessId={harness || "pi"}
          disabled={disabled || !harness || !workspaceId}
          loading={harness !== "" && workspaceId !== null && current === null}
          onSelect={(next) => onChange(harness, next)}
          onRefresh={load}
          emptyLabel="Agent's default"
          triggerLabel={model ? undefined : "Agent's default"}
          triggerAriaLabel="Choose the tool card model"
        />
        {model ? (
          <button type="button" className="ghost-icon" aria-label="Use the agent's default model" title="Use the agent's default model" disabled={disabled} onClick={() => onChange(harness, "")}>
            <IconX size={12} />
          </button>
        ) : null}
      </span>
      {current?.error ? <span className="form-desc">Model list unavailable: {current.error}</span> : null}
    </>
  );
}

function UnifiedNavigationSetting() {
  const [enabled, setEnabled] = useUnifiedNavigation();
  return <FormRow row="unified-navigation" label="Unified sessions" desc="An experimental, per-browser list of sessions across every harness. Restore the classic navigation at any time.">
    <Switch label="Unified sessions" checked={enabled} onChange={setEnabled} />
  </FormRow>;
}

const OPEN_CHATS_NOTE: Record<OpenChatsPlace, string> = {
  auto: "As tabs above the chat, while more than one is open.",
  always: "As tabs above the chat, from the first one.",
  sidebar: "As a list at the top of the sidebar, with no tabs above the chat.",
};

function OpenChatsSetting({ hidden }: { hidden: boolean }) {
  const [place, setPlace] = useOpenChatsPlace();
  return (
    <FormRow row="open-chats" hidden={hidden} label="Open chats" desc={OPEN_CHATS_NOTE[place]}>
      <Segmented<OpenChatsPlace>
        label="Open chats"
        value={place}
        options={[
          { value: "auto", label: "Automatic" },
          { value: "always", label: "Always tabs" },
          { value: "sidebar", label: "Sidebar" },
        ]}
        onChange={setPlace}
      />
    </FormRow>
  );
}

export function SettingsDialog({
  themes,
  onThemeFile,
  section,
  harnesses,
  workspaceId,
  onHarnessMark,
  onOpenMemory,
  onHarnessesSaved,
  onPair,
  signedInAs,
  onSignOut,
  version,
  notify,
  onToggleNotify,
  onTestNotify,
  onUiSaved,
  onVoiceSaved,
  onMemorySaved,
  busy,
  onClose,
}: {
  /** The theme library (theme.yml and ~/.config/awui/themes), shared with the theme menu so both stay current. */
  themes: { list: ThemeList | null; refresh: () => Promise<ThemeList | null> };
  /** A theme's file was edited: the page re-reads the active scheme. */
  onThemeFile: (id: string) => void;
  /** The section to open on (a `?settings=<id>` link); the one last used otherwise. */
  section?: string;
  onPair: () => void;
  signedInAs: string | null;
  onSignOut: () => void;
  version: string;
  notify: NotifyState;
  onToggleNotify: () => Promise<void>;
  onTestNotify: () => Promise<void>;
  /** Live server state, including the custom marks this machine uploaded. */
  harnesses: Bootstrap["harnesses"];
  /** The project whose model catalog the delegation-model picker reads (current project, else a known one). */
  workspaceId: string | null;
  /** Open the book only once the saved settings say it is on; closing Settings happens in App. */
  onOpenMemory: () => void;
  /** A custom agent's stored mark changed: selectors follow the server's small PNG. */
  onHarnessMark: (id: string, src: string | null) => void;
  /** The agent list was saved: every harness's status as the server now has it (order, on or off). */
  onHarnessesSaved: (harnesses: HarnessStatus[]) => void;
  /** The file's look settings changed: the open page follows without a reload. */
  onUiSaved: (ui: Partial<Bootstrap["ui"]>) => void;
  onVoiceSaved: () => void;
  onMemorySaved: (enabled: boolean) => void;
  /** A surface behind this dialog streams: a section change is a swap, and a run's rows must not be photographed. */
  busy?: boolean;
  onClose: () => void;
}) {
  const [server, setServer] = useState<ServerSettings | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  /** Each footer's Save wears its own face after an attempt, settling back to idle a beat later (the status
   *  keeps "Saved."). Two faces, not one: a failure in the form must never show on the Awui providers' Save. */
  const [formFace, setFormFace] = useState<SaveFace>("idle");
  const [awuiFace, setAwuiFace] = useState<SaveFace>("idle");
  const faceTimers = useRef<{ form?: ReturnType<typeof setTimeout>; awui?: ReturnType<typeof setTimeout> }>({});
  useEffect(() => () => {
    window.clearTimeout(faceTimers.current.form);
    window.clearTimeout(faceTimers.current.awui);
  }, []);
  const [restarting, setRestarting] = useState(false);
  /** Each ACP agent's last Test: its own line when it draws one, else its error. */
  const [acpTests, setAcpTests] = useState<Record<string, { busy: boolean; line?: string; error?: string }>>({});
  /** Local upload overrides until the parent's live bootstrap carries the returned URL. */
  const [iconOverrides, setIconOverrides] = useState<Record<string, string | undefined>>({});
  const [iconStates, setIconStates] = useState<Record<string, { busy: boolean; notice?: string; error?: string }>>({});
  // The awui harness's own providers; null until loaded, false when the harness is off.
  const [awui, setAwui] = useState<AwuiSettingsState | null>(null);
  /** The tool-card normalizer's last Test: the saved settings' answer, and the counters it moved. */
  const [normalizerTest, setNormalizerTest] = useState<{ busy: boolean; probe?: NormalizerProbe; error?: string } | null>(null);
  const [active, setActive] = useState<SectionId>(() => openingSection(section));
  const [query, setQuery] = useState("");
  /** A removed role is reversible until the next save closes the form's intent to change it. */
  const [roleUndo, setRoleUndo] = useState<RoleUndo | null>(null);
  /** A phone shows the rail, then the section it was sent to; a wide screen shows both at once. */
  const [detail, setDetail] = useState(isSection(section));
  const pane = useRef<HTMLDivElement>(null);
  /** Which section swap the pane's `view-transition-name` belongs to (see `choose`). */
  const swapGeneration = useRef(0);
  const rail = useRef<HTMLDivElement>(null);
  // What each row says, read from the page itself (every row carries data-settings-row), so the
  // search cannot drift from the rows on screen. Rows a search hides stay in the page to be read.
  const [index, setIndex] = useState<SettingsSectionText[]>([]);
  /** A section whose rows arrive after its own read (Connectors) asks for the index again when they land. */
  const [lateRows, setLateRows] = useState(0);

  useEffect(() => {
    void api<ServerSettings>("/api/settings")
      .then((s) => {
        setServer(s);
        setDraft(draftOf(s.values));
      })
      .catch((e: unknown) => setError(errorText(e)));
    // The Awui section exists only while that harness is registered, and its route answers 404
    // otherwise: a page with the harness off must not ask. A browser build without it never has one.
    if (harnesses.some((h) => h.id === "awui")) {
      void api<AwuiSettingsResponse>("/api/awui/settings")
        .then((c) => setAwui(draftAwui(c)))
        .catch(() => setAwui(null));
    }
  }, []);

  useEffect(() => {
    const root = pane.current;
    if (!root) return;
    setIndex(
      SECTIONS.map((s) => {
        const panel = root.querySelector(`#settings-panel-${s.id}`);
        return {
          id: s.id,
          label: s.label,
          rows: Array.from(panel?.querySelectorAll<HTMLElement>("[data-settings-row]") ?? [], (el) => ({ key: el.dataset.settingsRow ?? "", text: el.textContent ?? "" })),
        };
      }),
    );
  }, [draft !== null, server !== null, awui?.rows.length, lateRows]);

  const editable = Boolean(server?.editable && server.writable);
  const voiceEditable = editable && server?.launchEditable === true;
  const patch = server && draft ? patchOf(draft, server.values) : {};
  const dirty = Object.keys(patch).length > 0;
  const overridden = (key: keyof ServerSettingsValues) => server?.envOverrides.includes(key) ?? false;
  const field = (key: keyof ServerSettingsValues) => !editable || overridden(key);
  /** Show a result face on one footer's Save; `settle` puts the idle button back after a beat (the successful one). */
  const showFace = (owner: "form" | "awui", face: SaveFace, settle = false) => {
    window.clearTimeout(faceTimers.current[owner]);
    const set = owner === "form" ? setFormFace : setAwuiFace;
    set(face);
    if (settle) faceTimers.current[owner] = window.setTimeout(() => set("idle"), SAVE_FACE_MS);
  };
  const update = (change: Partial<Draft>) => {
    setDraft((d) => (d ? { ...d, ...change } : d));
    setSaved(false);
    // An edit takes a left-over failure face away: the button is the idle Save again until the next attempt.
    showFace("form", "idle");
  };

  /** Throw the draft away: the button goes back to the idle Save with it. */
  const discard = () => {
    if (server) setDraft(draftOf(server.values));
    showFace("form", "idle");
  };

  const save = async () => {
    if (!server || !draft || !dirty) return;
    setSaving(true);
    setError(null);
    // The face names the attempt from the first frame: an old result never sits through a new save.
    showFace("form", "saving");
    try {
      const next = await api<ServerSettings>("/api/settings", { method: "PUT", body: patch });
      setServer(next);
      setDraft(draftOf(next.values));
      setSaved(true);
      showFace("form", "saved", true);
      if (Object.keys(patch).some((key) => key.startsWith("voice"))) onVoiceSaved();
      onMemorySaved(next.values.memoryEnabled);
      // The server applied the agent list already; the page's menus follow without a reload.
      if (patch.harnessOrder !== undefined || patch.harnessesOff !== undefined) {
        void api<HarnessStatus[]>("/api/harnesses").then(onHarnessesSaved).catch(() => undefined);
      }
      if (
        patch.theme !== undefined ||
        patch.themeScheme !== undefined ||
        patch.textScale !== undefined ||
        patch.chatWidth !== undefined ||
        patch.density !== undefined ||
        patch.sidebarStyle !== undefined ||
        patch.toolStyle !== undefined ||
        patch.statusPlace !== undefined ||
        patch.followupMode !== undefined ||
        patch.font !== undefined ||
        patch.autocollapseSidebar !== undefined ||
        patch.showStatusBar !== undefined ||
        patch.herdr !== undefined
      ) {
        onUiSaved({
          theme: next.values.theme,
          themeScheme: next.values.themeScheme,
          textScale: next.values.textScale,
          chatWidth: next.values.chatWidth,
          density: next.values.density,
          sidebarStyle: next.values.sidebarStyle,
          toolStyle: next.values.toolStyle,
          statusPlace: next.values.statusPlace,
          followupMode: next.values.followupMode ?? "steer",
          font: next.values.font,
          autocollapseSidebar: next.values.autocollapseSidebar,
          showStatusBar: next.values.showStatusBar,
          ...(patch.herdr !== undefined ? { herdr: next.values.herdr } : {}),
        });
      }
    } catch (e) {
      setError(errorText(e));
      // A failed save says so on the button itself; it stays until the form is edited or saved again.
      showFace("form", "failed");
    } finally {
      setSaving(false);
    }
  };

  /** Every Awui edit path goes through here: it clears a left-over failure face, so the button is the plain
   *  Save again while the user types (a retry is the next press, not a stale "Couldn't save"). */
  const editAwui = (next: AwuiSettingsState) => {
    setAwui({ ...next, saved: false });
    showFace("awui", "idle");
  };

  const saveAwui = async () => {
    if (!awui || awui.busy) return;
    setAwui({ ...awui, busy: true, error: null, saved: false });
    showFace("awui", "saving");
    try {
      const providers: Record<string, { baseUrl: string; api: string; apiKey?: string }> = {};
      for (const r of awui.rows) {
        if (!r.name.trim() || !r.baseUrl.trim()) continue;
        // Blank key keeps the stored one (omitted); "-" is the form's clear sentinel, sent as "".
        providers[r.name.trim()] = { baseUrl: r.baseUrl.trim(), api: r.api.trim() || "openai-completions", ...(r.apiKey === "" ? {} : { apiKey: r.apiKey === "-" ? "" : r.apiKey }) };
      }
      // The toggle is sent only when it changed: a providers-only save must not re-seed Pi's list.
      const shareAuth = awui.shareAuth !== awui.loadedShareAuth ? awui.shareAuth : undefined;
      const next = await api<AwuiSettingsResponse>("/api/awui/settings", { method: "PUT", body: { providers, ...(shareAuth !== undefined ? { shareAuth } : {}) } });
      setAwui({ ...draftAwui(next), saved: true });
      showFace("awui", "saved", true);
    } catch (e) {
      setAwui({ ...awui, busy: false, error: errorText(e) });
      showFace("awui", "failed");
    }
  };

  /** systemd brings the server back; wait for it, then reload (on its new port, when that changed). */
  const restart = async () => {
    if (!server) return;
    setRestarting(true);
    setError(null);
    try {
      await api("/api/settings/restart", { body: {} });
    } catch (e) {
      setRestarting(false);
      setError(errorText(e));
      return;
    }
    const portChanged = server.restartPending.includes("port") && !server.envOverrides.includes("port");
    const origin = portChanged ? `${window.location.protocol}//${window.location.hostname}:${server.values.port}` : window.location.origin;
    const started = Date.now();
    await new Promise((r) => setTimeout(r, 1500));
    while (Date.now() - started < 60_000) {
      try {
        const res = await fetch(`${origin}/api/health`, { cache: "no-store", mode: portChanged ? "no-cors" : "same-origin" });
        if (portChanged || res.ok) {
          window.location.assign(`${origin}${window.location.pathname}${window.location.hash}`);
          return;
        }
      } catch {
        // still starting
      }
      await new Promise((r) => setTimeout(r, 700));
    }
    setRestarting(false);
    setError("The server has not come back yet; check its log (journalctl --user -u awui).");
  };

  const [notifyBusy, setNotifyBusy] = useState(false);
  const [chimes, setChimes] = useState(chimeOn);
  const [fluidEffects, setFluidEffectsState] = useState(fluidEffectsOn);
  const motionState = (on: boolean) => {
    setFluidEffects(on);
    setFluidEffectsState(on);
  };
  const [notifyError, setNotifyError] = useState<string | null>(null);
  const notifyOn = notify.mode === "push" || notify.mode === "page";
  const notifyAction = async (action: () => Promise<void>) => {
    setNotifyBusy(true);
    setNotifyError(null);
    try {
      await action();
    } catch (e) {
      setNotifyError(errorText(e));
    } finally {
      setNotifyBusy(false);
    }
  };

  const pendingText = server?.restartPending.map((k) => RESTART_LABEL[k]).join(", ") ?? "";

  // The scheme `base16` means in the form: the library pick, else theme.yml.
  const chosenScheme = draft ? (themes.list?.themes.find((t) => t.id === draft.themeScheme && !t.problem) ?? null) : null;
  const themeOptions = [
    { value: "", label: "Automatic", hint: "theme.yml if present, else the system" },
    { value: "system", label: "System" },
    { value: "light", label: "Light" },
    { value: "dark", label: "Dark" },
    { value: "base16", label: "base16", ...(chosenScheme ? { hint: chosenScheme.name } : {}) },
  ];
  const setAwuiRow = (i: number, change: Partial<AwuiProviderRow>) => awui && editAwui({ ...awui, rows: awui.rows.map((x, j) => (j === i ? { ...x, ...change } : x)) });

  const setAcpRow = (i: number, change: Partial<AcpAgentRow>) => draft && update({ acpAgents: draft.acpAgents.map((row, j) => (j === i ? { ...row, ...change } : row)) });
  const setAgentProfileRow = (i: number, change: Partial<AgentProfileRow>) => draft && update({ agentProfiles: draft.agentProfiles.map((row, j) => (j === i ? { ...row, ...change } : row)) });
  const markFor = (row: AcpAgentRow): { id: HarnessStatus["id"]; icon?: string } | undefined => {
    const id = row.id.trim();
    const existing = harnesses.find((h) => h.id === id);
    return (id && savedAcpIds.includes(id)) || existing ? { id: existing?.id ?? asHarnessId(id), icon: iconOverrides[id] ?? existing?.icon } : undefined;
  };
  const changeHarnessMark = async (row: AcpAgentRow, file: File | null) => {
    const id = row.id.trim();
    if (!id || (file === null && !(iconOverrides[id] ?? harnesses.find((h) => h.id === id)?.icon))) return;
    setIconStates((states) => ({ ...states, [id]: { busy: true } }));
    try {
      const next = file ? await uploadHarnessIcon(id, file) : await removeHarnessIcon(id);
      setIconOverrides((prev) => ({ ...prev, [id]: next.icon ?? undefined }));
      onHarnessMark(id, next.icon);
    } catch (e) {
      setIconStates((states) => ({ ...states, [id]: { busy: false, error: errorText(e) } }));
      return;
    }
    setIconStates((states) => ({ ...states, [id]: { busy: false, notice: file ? "Saved." : "Removed. The neutral fallback is shown instead." } }));
  };

  /** One canned probe request through the saved settings' backend: never this machine's tool output. */
  const testNormalizer = async () => {
    setNormalizerTest({ busy: true });
    try {
      setNormalizerTest({ busy: false, probe: await api<NormalizerProbe>("/api/settings/normalizer/test", { method: "POST" }) });
    } catch (e) {
      setNormalizerTest({ busy: false, error: errorText(e) });
    }
  };

  /** The ids config.yml has now: a row must be saved before the server can handshake with it. */
  const savedAcpIds = server?.values.acpAgents.map((agent) => agent.id) ?? [];
  /** One handshake, no model call: what the saved agent calls itself and what it advertises. */
  const testAcp = async (row: AcpAgentRow) => {
    const id = row.id.trim();
    if (!id) return;
    setAcpTests((tests) => ({ ...tests, [id]: { busy: true } }));
    try {
      const probe = await api<AcpAgentProbe>("/api/settings/acp/test", { method: "POST", body: { id } });
      const said = [probe.agentName ?? "The agent", probe.version ? `v${probe.version}` : ""].filter(Boolean).join(" ");
      const bits = [probe.resume ? (probe.replay ? "resumes with history" : "resumes without history") : "no resume", probe.images ? "images" : "no images", probe.mcpHttp ? "HTTP MCP" : "stdio MCP"];
      const methods = probe.authMethods.length > 0 ? `; sign-in: ${probe.authMethods.join(", ")}` : "; no sign-in methods";
      const warnings = probe.warnings.length > 0 ? ` — ${probe.warnings.join(" ")}` : "";
      setAcpTests((tests) => ({ ...tests, [id]: { busy: false, line: `${said}: ${bits.join(", ")}${methods}${warnings}` } }));
    } catch (e) {
      setAcpTests((tests) => ({ ...tests, [id]: { busy: false, error: errorText(e) } }));
    }
  };

  // A section exists once it has something to show: the server's form once it loaded, the awui
  // harness's own when the harness is registered. Invitations and Connectors need only their own reads.
  const sections = SECTIONS.filter((s) => (s.id === "device" || s.id === "invites" || s.id === "computers" || s.id === "connectors" ? true : s.id === "awui" ? awui !== null : draft !== null));
  const current = sections.find((s) => s.id === active)?.id ?? "device";
  const currentLabel = SECTIONS.find((s) => s.id === current)?.label ?? "";
  const matches = useMemo(() => matchSettings(index, query), [index, query]);
  const railSections = matches ? sections.filter((s) => matches.sections.includes(s.id)) : sections;
  /** Where the open section sits in the rail as the search leaves it: its face glides to that row. */
  const railAt = railSections.findIndex((s) => s.id === current);
  /** Whether a row survives the search (every row does when nothing was typed). */
  const shows = (id: SectionId, row: string) => {
    const rows = matches?.rows[id];
    return rows === undefined || rows.includes(row);
  };
  // A field the save would be refused for: the rail says which section holds it, so a fix is
  // never hidden behind a section nobody opened.
  const port = draft?.port.trim() ?? "";
  const issues: Partial<Record<SectionId, string>> = {};
  if (draft && editable && (port === "" || Number(port) < 1 || Number(port) > 65_535)) {
    issues.network = port === "" ? "The port cannot be empty." : "The port must be between 1 and 65535.";
  }
  if (draft && editable && draft.acpAgents.length > 0) {
    const ids = draft.acpAgents.map((row) => row.id.trim());
    if (ids.some((id) => !/^[a-z0-9][a-z0-9-]{0,31}$/.test(id))) issues.acp = "An id is a lowercase slug: letters, digits, and - (at most 32), not starting with -.";
    else if (new Set(ids).size !== ids.length) issues.acp = "Two ACP agents share an id.";
    else if (draft.acpAgents.some((row) => !row.command.trim())) issues.acp = "An ACP agent needs the command that starts it.";
  }
  if (draft && editable) {
    const issue = draft.orchestrationRoles.map((role, index, all) => roleIssue(role, all, { policy: {
      allowedModels: draft.orchestrationAllowedModels.length > 0 ? draft.orchestrationAllowedModels : undefined,
      deniedModels: draft.orchestrationDeniedModels,
    } })).find(Boolean);
    const named = draft.orchestrationRoles.find((role, index, all) => roleIssue(role, all, { policy: { allowedModels: draft.orchestrationAllowedModels.length > 0 ? draft.orchestrationAllowedModels : undefined, deniedModels: draft.orchestrationDeniedModels } }));
    if (issue) issues.agents ??= `${named?.name.trim() || "New role"}: ${issue}`;
  }
  if (draft && editable) {
    const result = fallbacksSchema.safeParse(draft.fallbacks);
    if (!result.success) issues.fallbacks = "Check the fallback harness, model and thinking level.";
  }
  if (draft && editable && draft.agentProfiles.length > 1) {
    const names = draft.agentProfiles.map((row) => row.name.trim().toLowerCase()).filter(Boolean);
    if (new Set(names).size !== names.length) issues.agents = "Two shared profiles share a name.";
  }
  const launchIssues: Record<string, string | null> = Object.fromEntries(Object.entries(draft?.harnessLaunch ?? {}).map(([id, d]) => [id, launchIssue(d)]));
  if (draft && editable) {
    const first = Object.entries(launchIssues).find(([, issue]) => issue !== null);
    const named = first ? harnesses.find((h) => h.id === first[0])?.displayName ?? first[0] : null;
    if (first && first[1]) issues.agents ??= `${named}: ${first[1]}`;
  }
  const instanceIssue = draft ? instancesIssue(draft.harnessInstances) : null;
  if (draft && editable && instanceIssue) issues.agents ??= instanceIssue;
  if (draft && editable && draft.harnessCheckMinutes.trim() !== "") {
    const every = Number(draft.harnessCheckMinutes);
    if (!Number.isInteger(every) || every < 0 || every > 1440) issues.agents ??= "Check the agents every 0–1440 minutes (0 is never).";
  }
  if (draft && editable) {
    const thresholds = [draft.normalizerMinChoiceProbability, draft.normalizerMinNoul];
    if (thresholds.some((value) => Number.isNaN(Number(value)) || Number(value) <= 0 || Number(value) > 1)) issues.normalizer = "Both tool-card thresholds are numbers between 0.05 and 1.";
    else if (draft.normalizerTimeoutMs.trim() !== "" && (!Number.isInteger(Number(draft.normalizerTimeoutMs)) || Number(draft.normalizerTimeoutMs) < 100 || Number(draft.normalizerTimeoutMs) > 5000)) {
      issues.normalizer = "The tool-card timeout is 100–5000 ms, or empty for the service's own default.";
    } else if (!Number.isInteger(Number(draft.normalizerRequestsPerHour)) || Number(draft.normalizerRequestsPerHour) < 1 || Number(draft.normalizerRequestsPerHour) > 500) issues.normalizer = "Tool-card requests per hour is a number from 1 to 500.";
    else if (draft.normalizerEnabled && normalizerMissing(draft)) issues.normalizer = `Tool cards: ${normalizerMissing(draft)}`;
  }

  // The chosen source decides which rows are worth showing; a search shows them all, so a match is never hidden.
  const normalizerBackend = draft?.normalizerBackend ?? "chat";
  // Your own decision server is listed only once it is set up (config.yml): a chat model needs no such service.
  const decisionServer = normalizerBackend === "local-clef-flash" || !!server?.values.normalizerEndpoint;
  const sourceIs = (...sources: NormalizerBackend[]) => matches !== null || sources.includes(normalizerBackend);

  // Typing a search that no section's open rows match opens the first section that does: the
  // pane never sits on an empty section while another holds what was asked for.
  useEffect(() => {
    if (!matches || matches.sections.length === 0 || matches.sections.includes(current)) return;
    const first = matches.sections[0];
    if (isSection(first)) setActive(first);
  }, [matches, current]);

  /**
   * Open a section. The rail's face glides to the row by itself, so the pane is the one thing that swaps: it
   * is named for the transition and comes back as a short crossfade while the rail and the dialog's chrome stay
   * still. In the list/detail layout (a narrow window, a phone) the two panes trade places instead, which is a
   * reveal and not a swap — no transition there. A stream behind the dialog or a reader who asked for no motion
   * gets the plain cut too (morph.ts's `viewTransition`, the app's one guard).
   */
  const choose = (id: SectionId) => {
    const open = () => {
      setActive(id);
      setDetail(true);
    };
    saveStored(LAST_SECTION, id);
    const paneEl = pane.current;
    // The same query settings.css turns the two panes into a list and a detail (max-width: 640px).
    const listDetail = window.matchMedia("(max-width: 640px)").matches;
    if (id === active || !paneEl || listDetail) {
      open();
      return;
    }
    // Fast arrow-key steps skip the running swap; the name belongs to the newest one, so only it clears it.
    const generation = ++swapGeneration.current;
    paneEl.style.viewTransitionName = "settings-detail";
    const done = () => {
      if (swapGeneration.current === generation) paneEl.style.viewTransitionName = "";
    };
    const transition = viewTransition(() => flushSync(open), { busy });
    // A swap that did not start has already run its commit, so the name must not linger for a later one.
    if (transition) void transition.finished.finally(done);
    else done();
  };

  /** Arrow keys move through the rail, as a tab list's do (the chosen section opens as it is passed). */
  const railKeys = (e: KeyboardEvent<HTMLDivElement>) => {
    const at = railSections.findIndex((s) => s.id === current);
    const last = railSections.length - 1;
    const next = e.key === "ArrowDown" ? (at >= last ? 0 : at + 1) : e.key === "ArrowUp" ? (at <= 0 ? last : at - 1) : e.key === "Home" ? 0 : e.key === "End" ? last : -1;
    const target = railSections[next];
    if (next < 0 || !target) return;
    e.preventDefault();
    choose(target.id);
    rail.current?.querySelectorAll<HTMLElement>('[role="tab"]')[next]?.focus();
  };

  return (
    <Dialog title="Settings" onClose={onClose} className={`dialog-wide settings-dialog${detail ? " is-detail" : ""}`}>
      <div className="settings-rail">
        <input
          type="search"
          className="input settings-rail-search"
          aria-label="Search settings"
          placeholder="Search settings"
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setDetail(false);
          }}
          // Escape empties the search rather than closing the dialog: clearing a filter is what it means here.
          onKeyDown={(e) => {
            if (e.key !== "Escape" || !query) return;
            e.preventDefault();
            setQuery("");
          }}
        />
        <div className="settings-rail-list" role="tablist" aria-label="Settings sections" aria-orientation="vertical" ref={rail} onKeyDown={railKeys}>
          {/* The open section's face, one element that glides down the rail (SlidingIndicator, indicator.css). */}
          <SlidingIndicator target={rail} active={railAt} of=".settings-rail-item" axis="y" className="settings-rail-face" />
          {railSections.map((s) => (
            <button
              key={s.id}
              type="button"
              role="tab"
              id={`settings-tab-${s.id}`}
              className="settings-rail-item"
              aria-selected={current === s.id}
              aria-controls={`settings-panel-${s.id}`}
              aria-describedby={issues[s.id] ? `settings-issue-${s.id}` : undefined}
              title={issues[s.id]}
              tabIndex={current === s.id ? 0 : -1}
              onClick={() => choose(s.id)}
            >
              <span className="settings-rail-label">{s.label}</span>
              {issues[s.id] ? <span className="settings-rail-flag" aria-hidden="true" /> : null}
            </button>
          ))}
        </div>
        {matches && railSections.length === 0 ? <p className="settings-rail-empty">Nothing matches “{query.trim()}”.</p> : null}
        {SECTIONS.filter((s) => issues[s.id]).map((s) => (
          <span key={s.id} id={`settings-issue-${s.id}`} className="visually-hidden">
            {issues[s.id]}
          </span>
        ))}
      </div>

      <div className="settings-pane" ref={pane}>
        {/* Phones: the rail is the list, this is the section it opened. */}
        <button type="button" className="settings-back" onClick={() => setDetail(false)}>
          <span aria-hidden="true">‹</span> Sections
        </button>

        <section className="form-section" id="settings-panel-device" role="tabpanel" aria-labelledby="settings-device" hidden={current !== "device"}>
          <h3 id="settings-device">This device</h3>
          <div className="form-card">
            <FormRow row="pair" hidden={!shows("device", "pair")} label="Other devices" desc={signedInAs ? `Signed in as ${signedInAs}.` : "Open awui on a phone by scanning a code."}>
              <button type="button" className="btn btn-small" onClick={onPair}>
                Pair phone
              </button>
              {signedInAs ? (
                <button type="button" className="btn btn-small btn-ghost" onClick={onSignOut} title={`Signed in as ${signedInAs}`}>
                  Sign out
                </button>
              ) : null}
            </FormRow>
            <FormRow
              row="notify"
              hidden={!shows("device", "notify")}
              label="Notifications"
              descId="notify-note"
              desc={
                notifyError ??
                `${NOTIFY_NOTE[notify.mode]}${notify.why === "insecure" ? " Push needs HTTPS (Tailscale Serve) or this machine." : notify.why === "no-push" ? " This browser has no push service." : ""}`
              }
            >
              {notifyOn ? (
                <button type="button" className="btn btn-small btn-ghost" disabled={notifyBusy} onClick={() => void notifyAction(onTestNotify)}>
                  Send a test
                </button>
              ) : null}
              <Switch label="Notifications" describedBy="notify-note" checked={notifyOn} disabled={notifyBusy || notify.mode === "unsupported"} onChange={() => void notifyAction(onToggleNotify)} />
            </FormRow>
            <UnifiedNavigationSetting />
            <OpenChatsSetting hidden={!shows("device", "open-chats")} />
            <FormRow row="sound" hidden={!shows("device", "sound")} label="Sound" desc="A chime, in this browser, when a chat finishes out of sight or asks for an answer." toggle>
              <Switch
                label="Sound"
                checked={chimes}
                onChange={(on) => {
                  setChime(on);
                  setChimes(on);
                  if (on) chime();
                }}
              />
            </FormRow>
          </div>
        </section>

        {!draft ? (
            current === "device" || current === "awui" || current === "invites" || current === "computers" ? (
            current === "invites" ? <InvitationsPanel current={current} /> : current === "computers" ? <ComputersPanel current={current} /> : null
          ) : (
            <section className="form-section" id={`settings-panel-${current}`} role="tabpanel" aria-labelledby="settings-loading">
              <h3 id="settings-loading">{currentLabel}</h3>
              {error ? (
                <p className="notice notice-error" role="alert">
                  {error}
                </p>
              ) : (
                <p className="form-note">Loading…</p>
              )}
            </section>
          )
        ) : (
          <form
            id="settings-form"
            className="settings-form"
            onSubmit={(e) => {
              e.preventDefault();
              void save();
            }}
          >
            <section className="form-section" id="settings-panel-look" role="tabpanel" aria-labelledby="settings-look" hidden={current !== "look"}>
              <h3 id="settings-look">Appearance</h3>
              <p className="form-note">
                {server && !server.writable
                  ? "This server runs without a settings folder, so there is nothing to save to."
                  : server && !server.editable
                    ? "These live in config.yml on the machine running the server; change them there."
                    : "Saved to config.yml for every device: it applies here at once, and on other devices at their next page load (atui at its next start)."}
              </p>
              <div className="form-card">
                <FormRow
                  row="theme"
                  hidden={!shows("look", "theme")}
                  label="Theme"
                  desc={draft.theme === "base16" ? (chosenScheme ? `The ${chosenScheme.name} scheme${chosenScheme.id === null ? " from theme.yml" : ""}.` : "A base16 scheme: choose one below.") : "Follow the system, pin light or dark, or use a base16 scheme."}
                >
                  <Select label="Theme" value={draft.theme} disabled={!editable} options={themeOptions} onChange={(theme) => update({ theme: theme as ThemeChoice | "" })} />
                </FormRow>
                <FormRow row="schemes" hidden={!shows("look", "schemes")} label="Schemes" desc="base16 and base24 themes, kept in ~/.config/awui/themes. Choosing one makes the theme base16." stack>
                  <ThemeLibrary
                    list={themes.list}
                    refresh={themes.refresh}
                    chosen={draft.theme === "base16" ? schemeKey(draft.themeScheme) : draft.theme || "auto"}
                    editable={editable}
                    onChoose={(themeScheme) => update({ theme: "base16", themeScheme })}
                    onChanged={onThemeFile}
                  />
                </FormRow>
                <FormRow row="text-size" hidden={!shows("look", "text-size")} label="Chat text size" desc="The conversation and the composer; menus keep their size.">
                  <div className="text-slider">
                    <input
                      type="range"
                      className="text-slider-input"
                      aria-label="Chat text size"
                      disabled={!editable}
                      min={SCALE_MIN}
                      max={SCALE_MAX}
                      step={0.01}
                      value={draft.textScale}
                      style={{ "--slider-fill": `${SCALE_MAX <= SCALE_MIN ? 0 : Math.min(100, Math.max(0, ((draft.textScale - SCALE_MIN) / (SCALE_MAX - SCALE_MIN)) * 100))}%` } as CSSProperties}
                      onChange={(e) => update({ textScale: Number(e.target.value) })}
                    />
                    {/* The reset slot sits before the value, so the value ends on the controls' right edge whether or not the slot is filled. */}
                    <span className="text-slider-reset">
                      {draft.textScale !== 1 ? (
                        <button type="button" className="ghost-icon" aria-label="Reset text size" title="Reset to 100%" disabled={!editable} onClick={() => update({ textScale: 1 })}>
                          <IconRefresh size={14} />
                        </button>
                      ) : null}
                    </span>
                    <output className="text-slider-value" aria-live="off">
                      {Math.round(draft.textScale * 100)}%
                    </output>
                  </div>
                </FormRow>
                <FormRow row="width" hidden={!shows("look", "width")} label="Chat width" desc={WIDTH_NOTE[draft.chatWidth]}>
                  <Segmented<ChatWidth>
                    label="Chat width"
                    value={draft.chatWidth}
                    disabled={!editable}
                    options={[
                      { value: "comfortable", label: "Comfortable", title: "960px" },
                      { value: "wide", label: "Wide", title: "1400px" },
                      { value: "full", label: "Full", title: "The whole pane" },
                    ]}
                    onChange={(chatWidth) => update({ chatWidth })}
                  />
                </FormRow>
                <FormRow row="density" hidden={!shows("look", "density")} label="Density" desc={draft.density === "compact" ? "Tighter rows and gaps, with a mouse (touch keeps the larger sizes)." : "Room to breathe between rows."}>
                  <Segmented<Density>
                    label="Density"
                    value={draft.density}
                    disabled={!editable}
                    options={[
                      { value: "comfortable", label: "Comfortable" },
                      { value: "compact", label: "Compact" },
                    ]}
                    onChange={(density) => update({ density })}
                  />
                </FormRow>
                <FormRow row="motion" hidden={!shows("look", "motion")} label="Motion" desc="Liquid capillary and progress fills on this device. System reduced motion keeps them still.">
                  <Segmented<"liquid" | "simple">
                    label="Motion"
                    value={fluidEffects ? "liquid" : "simple"}
                    options={[{ value: "liquid", label: "Liquid" }, { value: "simple", label: "Simple bars" }]}
                    onChange={(next) => motionState(next === "liquid")}
                  />
                </FormRow>
                <FormRow
                  row="sidebar"
                  hidden={!shows("look", "sidebar")}
                  label="Sidebar"
                  desc={draft.sidebarStyle === "compact" ? "One line per chat: its title and its age. Rest on one for its project, branch and status." : "Sessions set apart: a line between rows, and each clock against its title."}
                >
                  <Segmented<SidebarStyle>
                    label="Sidebar"
                    value={draft.sidebarStyle}
                    disabled={!editable}
                    options={[
                      { value: "separated", label: "Separated" },
                      { value: "compact", label: "Compact" },
                    ]}
                    onChange={(sidebarStyle) => update({ sidebarStyle })}
                  />
                </FormRow>
                <FormRow
                  row="tools"
                  hidden={!shows("look", "tools")}
                  label="Tool calls"
                  desc={draft.toolStyle === "zen" ? "One quiet line per call and nothing more: no card, a hairline rail, and a call's detail only when you open it." : draft.toolStyle === "lines" ? "Each call its own line under the run's counts, with no card around them." : "A run's calls grouped as one card, with a mark per call and an opened call's output under it."}
                >
                  <Segmented<ToolStyle>
                    label="Tool calls"
                    value={draft.toolStyle}
                    disabled={!editable}
                    options={[
                      { value: "cards", label: "Cards", title: "One card per run" },
                      { value: "lines", label: "Lines", title: "A line per call" },
                      { value: "zen", label: "Zen", title: "The quietest line per call" },
                    ]}
                    onChange={(toolStyle) => update({ toolStyle })}
                  />
                </FormRow>
                <FormRow
                  row="status"
                  hidden={!shows("look", "status")}
                  label="Status indicators"
                  desc={
                    draft.statusPlace === "panel"
                      ? "Git, direnv, the queue, todos and jobs sit in the context panel on every screen; its button counts them while it is shut."
                      : draft.statusPlace === "composer"
                        ? "One island above the composer on every screen, phones too. It takes in the Active work panel: agents, side chats, reviews, context and usage."
                        : "Above the composer on a desk; in the context panel's sheet on a phone, where they would cost the conversation its height."
                  }
                >
                  <Segmented<StatusPlace>
                    label="Status indicators"
                    value={draft.statusPlace}
                    disabled={!editable}
                    options={[
                      { value: "auto", label: "Automatic", title: "The context panel on a phone, above the composer elsewhere" },
                      { value: "panel", label: "Context panel", title: "In the context panel on every screen" },
                      { value: "composer", label: "Live Island", title: "Everything in the island above the composer, on every screen" },
                    ]}
                    onChange={(statusPlace) => update({ statusPlace })}
                  />
                </FormRow>
                <FormRow
                  row="followup"
                  hidden={!shows("look", "followup")}
                  label="While the agent is working, a sent message…"
                  desc={draft.followupMode === "queue" ? "Wait until this run settles before sending it. The editable queue stays above the composer." : "Correct the active run. A harness that cannot steer queues instead; one that cannot queue steers."}
                >
                  <Segmented<FollowupMode>
                    label="While the agent is working, a sent message"
                    value={draft.followupMode}
                    disabled={!editable}
                    options={[
                      { value: "steer", label: "Steer", title: "Correct the active run" },
                      { value: "queue", label: "Queue", title: "Send after this run settles" },
                    ]}
                    onChange={(followupMode) => update({ followupMode })}
                  />
                </FormRow>
                <FormRow row="font" hidden={!shows("look", "font")} label="Font" desc={draft.font === "system" ? "This device's own system font, as other apps here use." : `${BUNDLED_FONT}, shipped with awui, so every device reads the same.`}>
                  <Segmented<UiFont>
                    label="Font"
                    value={draft.font}
                    disabled={!editable}
                    options={[
                      { value: "bundled", label: BUNDLED_FONT, title: "Shipped with awui" },
                      { value: "system", label: "System", title: "This device's font" },
                    ]}
                    onChange={(font) => update({ font })}
                  />
                </FormRow>
              </div>
            </section>

            <section className="form-section" id="settings-panel-layout" role="tabpanel" aria-labelledby="settings-layout" hidden={current !== "layout"}>
              <h3 id="settings-layout">Layout</h3>
              <div className="form-card">
                <FormRow row="autocollapse" hidden={!shows("layout", "autocollapse")} label="Fold the sidebar away in narrow windows" desc="It comes back as a drawer from the edge." toggle>
                  <Switch label="Fold the sidebar away in narrow windows" checked={draft.autocollapseSidebar} disabled={!editable} onChange={(autocollapseSidebar) => update({ autocollapseSidebar })} />
                </FormRow>
                <FormRow row="status-bar" hidden={!shows("layout", "status-bar")} label="Status bar" desc="Off by default: a thin strip under the conversation with the connection, the folder, and the version. The header and this dialog say both already." toggle>
                  <Switch label="Status bar" checked={draft.showStatusBar} disabled={!editable} onChange={(showStatusBar) => update({ showStatusBar })} />
                </FormRow>
                <FormRow row="herdr" hidden={!shows("layout", "herdr")} label="Work with herdr" desc="Mark the sessions open in its panes, and let atui in a pane report its chats." toggle>
                  <Switch label="Work with herdr" checked={draft.herdr} disabled={field("herdr")} onChange={(herdr) => update({ herdr })} />
                </FormRow>
              </div>
            </section>

            <section className="form-section" id="settings-panel-voice" role="tabpanel" aria-labelledby="settings-voice" hidden={current !== "voice"}>
              <h3 id="settings-voice">Voice</h3>
              <p className="form-note">
                Dictation puts the transcript in your draft. Recordings go to the selected provider and awui does not save the audio.
                {voiceEditable ? null : " Voice settings can only be edited on the machine running the server."}
              </p>
              <div className="form-card">
                <FormRow row="voice-provider" hidden={!shows("voice", "voice-provider")} label="Provider" desc="Choose where awui sends microphone recordings for transcription.">
                  <Select label="Voice provider" value={draft.voiceProvider} disabled={!voiceEditable} options={[
                    { value: "", label: "Off" },
                    { value: "openai-compatible", label: "OpenAI-compatible" },
                    { value: "whisper-cli", label: "Local whisper-cli" },
                  ]} onChange={(voiceProvider) => update({ voiceProvider: voiceProvider as Draft["voiceProvider"] })} />
                </FormRow>
                {draft.voiceProvider === "openai-compatible" ? <>
                  <FormRow row="voice-endpoint" hidden={!shows("voice", "voice-endpoint")} label="Endpoint" desc="The server sends audio to this base URL followed by /audio/transcriptions.">
                    <input className="input" aria-label="Voice endpoint" placeholder="https://api.openai.com/v1" value={draft.voiceEndpoint} maxLength={2048} disabled={!voiceEditable} onChange={(e) => update({ voiceEndpoint: e.target.value })} />
                  </FormRow>
                  <FormRow row="voice-model" hidden={!shows("voice", "voice-model")} label="Model" desc="The transcription model name on that endpoint.">
                    <input className="input" aria-label="Voice model" placeholder="whisper-1" value={draft.voiceModel} maxLength={128} disabled={!voiceEditable} onChange={(e) => update({ voiceModel: e.target.value })} />
                  </FormRow>
                  <FormRow row="voice-speak-model" hidden={!shows("voice", "voice-speak-model")} label="Read aloud model" desc="Reads replies through the same endpoint. Leave empty to turn it off.">
                    <input className="input" aria-label="Read aloud model" placeholder="tts-1" value={draft.voiceSpeakModel} maxLength={128} disabled={!voiceEditable} onChange={(e) => update({ voiceSpeakModel: e.target.value })} />
                  </FormRow>
                  <FormRow row="voice-speak-voice" hidden={!shows("voice", "voice-speak-voice")} label="Read aloud voice" desc="The voice name on that endpoint.">
                    <input className="input" aria-label="Read aloud voice" placeholder="alloy" value={draft.voiceSpeakVoice} maxLength={128} disabled={!voiceEditable} onChange={(e) => update({ voiceSpeakVoice: e.target.value })} />
                  </FormRow>
                  <FormRow row="voice-api-key" hidden={!shows("voice", "voice-api-key")} label="API key" desc="Stored in config.yml on the server. Leave blank to keep the key or enter a dash to clear it.">
                    <input className="input" type="password" aria-label="Voice API key" autoComplete="off" placeholder={server?.values.hasVoiceKey ? "Key saved" : "Optional"} value={draft.voiceApiKey} maxLength={512} disabled={!voiceEditable} onChange={(e) => update({ voiceApiKey: e.target.value })} />
                  </FormRow>
                </> : null}
                {draft.voiceProvider === "whisper-cli" ? (
                  <FormRow row="voice-whisper-model" hidden={!shows("voice", "voice-whisper-model")} label="Model file" desc="Absolute path to an installed Whisper model. The server needs whisper-cli and ffmpeg on PATH.">
                    <input className="input" aria-label="Whisper model file" value={draft.voiceWhisperModel} maxLength={4096} disabled={!voiceEditable} onChange={(e) => update({ voiceWhisperModel: e.target.value })} />
                  </FormRow>
                ) : null}
                <FormRow row="voice-mode" hidden={!shows("voice", "voice-mode")} label="Recording mode" desc="Hold the mic or shortcut to speak, or press once to start and again to stop.">
                  <Segmented<VoiceMode> label="Recording mode" value={draft.voiceShortcutMode} disabled={!voiceEditable} options={[
                    { value: "hold", label: "Hold" },
                    { value: "toggle", label: "Toggle" },
                  ]} onChange={(voiceShortcutMode) => update({ voiceShortcutMode })} />
                </FormRow>
                <FormRow row="voice-language" hidden={!shows("voice", "voice-language")} label="Language" desc="Use auto to detect speech or enter a language tag such as en or pt-BR.">
                  <input className="input" aria-label="Voice language" value={draft.voiceLanguage} maxLength={16} disabled={!voiceEditable} onChange={(e) => update({ voiceLanguage: e.target.value })} />
                </FormRow>
              </div>
            </section>

            <section className="form-section" id="settings-panel-normalizer" role="tabpanel" aria-labelledby="settings-normalizer" hidden={current !== "normalizer"}>
              <h3 id="settings-normalizer">Tool cards</h3>
              <p className="form-note">
                awui reads the results of common tests, builds, linters and git by itself. For any other command, a model can read the output and write its result on the row: “41 passed”, “2 errors”. The row is drawn at once and the
                result follows, always in the words the command printed.
              </p>
              <div className="form-card">
                <FormRow
                  row="normalizer-enabled"
                  label="Read other results with a model"
                  desc={
                    draft.normalizerEnabled
                      ? "On: the output of such commands goes to the source below, with home paths shortened and anything that looks like a secret removed."
                      : (normalizerMissing(draft) ?? "Off: nothing is sent and nothing is spent.")
                  }
                  toggle
                >
                  <Switch
                    label="Read other results with a model"
                    checked={draft.normalizerEnabled}
                    disabled={!editable || (normalizerMissing(draft) !== null && !draft.normalizerEnabled)}
                    onChange={(normalizerEnabled) => update({ normalizerEnabled })}
                  />
                </FormRow>
                <FormRow row="normalizer-backend" label="Source" desc={NORMALIZER_EGRESS[draft.normalizerBackend]}>
                  <Select label="Tool card source" value={draft.normalizerBackend} options={NORMALIZER_SOURCES.filter((source) => source.value !== "local-clef-flash" || decisionServer)} disabled={!editable} onChange={(value) => update({ normalizerBackend: value as NormalizerBackend })} />
                </FormRow>
                {sourceIs("agent") ? (
                  <FormRow row="normalizer-agent" label="Agent and model" desc="Agents that can open a chat which changes nothing. Without a model, the agent's own default answers.">
                    <CardReaderPicker harnesses={harnesses} workspaceId={workspaceId} harness={draft.normalizerAgentHarness} model={draft.normalizerAgentModel} disabled={!editable} onChange={(normalizerAgentHarness, normalizerAgentModel) => update({ normalizerAgentHarness, normalizerAgentModel })} />
                  </FormRow>
                ) : null}
                {sourceIs("openai-api") ? (
                  <>
                    <FormRow row="normalizer-api" label="Address and model" desc={"With llama.cpp, run “llama serve -hf <model>” and enter http://127.0.0.1:9931/v1. Elsewhere, it is the address before /chat/completions. Plain http only works on your own network."}>
                      <input className="input" aria-label="API address" placeholder="http://127.0.0.1:9931/v1" value={draft.normalizerApiBaseUrl} disabled={!editable} onChange={(e) => update({ normalizerApiBaseUrl: e.target.value })} />
                      <input className="input" aria-label="API model" placeholder="model id" value={draft.normalizerApiModel} disabled={!editable} onChange={(e) => update({ normalizerApiModel: e.target.value })} />
                    </FormRow>
                    <SecretRow row="normalizer-api-key" label="API key" set={server?.values.hasNormalizerApiKey === true} note="Leave it empty for a local server that asks for none. A new address needs its key again." value={draft.normalizerApiKey} disabled={!editable} onChange={(normalizerApiKey) => update({ normalizerApiKey })} />
                  </>
                ) : null}
                {decisionServer && sourceIs("local-clef-flash") ? (
                  <FormRow row="normalizer-endpoint" label="Server address" desc="The full address it answers at, path included.">
                    <input className="input" aria-label="Decision server address" placeholder="full address" value={draft.normalizerEndpoint} disabled={!editable} onChange={(e) => update({ normalizerEndpoint: e.target.value })} />
                  </FormRow>
                ) : null}
                {sourceIs("workers-ai-clef-flash") ? (
                  <>
                    <FormRow row="normalizer-cloudflare-account" label="Account" desc="The account id Cloudflare's dashboard shows.">
                      <input className="input" aria-label="Cloudflare account id" placeholder="account id" value={draft.normalizerCloudflareAccountId} disabled={!editable} onChange={(e) => update({ normalizerCloudflareAccountId: e.target.value })} />
                    </FormRow>
                    <SecretRow row="normalizer-cloudflare-token" label="Cloudflare API token" set={server?.values.hasCloudflareToken === true} value={draft.normalizerCloudflareApiToken} disabled={!editable} onChange={(normalizerCloudflareApiToken) => update({ normalizerCloudflareApiToken })} />
                  </>
                ) : null}
                {sourceIs("local-clef-flash", "workers-ai-clef-flash") ? (
                  <FormRow row="normalizer-decision-model" label="Model" desc="The decision model the service should run. Empty uses clef-flash.">
                    <input className="input" aria-label="Decision model" placeholder="clef-flash" value={draft.normalizerDecisionModel} disabled={!editable} onChange={(e) => update({ normalizerDecisionModel: e.target.value })} />
                  </FormRow>
                ) : null}
                {sourceIs("jev") ? (
                  <>
                    <FormRow row="normalizer-jev-url" label="Address and model" desc="TypeSafe's own service, or a proxy for it. Pin a version such as jev-1.14.0 to hold it.">
                      <input className="input" aria-label="Jev endpoint" placeholder="https://api.typesafe.ai/v1/systemone" value={draft.normalizerJevBaseUrl} disabled={!editable} onChange={(e) => update({ normalizerJevBaseUrl: e.target.value })} />
                      <input className="input" aria-label="Jev model" placeholder="jev-latest" value={draft.normalizerJevModel} disabled={!editable} onChange={(e) => update({ normalizerJevModel: e.target.value })} />
                    </FormRow>
                    <SecretRow row="normalizer-jev-key" label="Jev API key" set={server?.values.hasJevKey === true} note="TYPESAFE_API_KEY in the server's environment wins over this one." value={draft.normalizerJevApiKey} disabled={!editable} onChange={(normalizerJevApiKey) => update({ normalizerJevApiKey })} />
                  </>
                ) : null}
                {sourceIs("command-code-jev") ? (
                  <SecretRow row="normalizer-command-code-key" label="Command Code API key" set={server?.values.hasCommandCodeKey === true} note="CMD_API_KEY in the server's environment wins over this one." value={draft.normalizerCommandCodeApiKey} disabled={!editable} onChange={(normalizerCommandCodeApiKey) => update({ normalizerCommandCodeApiKey })} />
                ) : null}
                {sourceIs("chat", "agent", "openai-api") ? (
                  <>
                    <FormRow row="normalizer-live-progress" label="Progress for unknown jobs" desc="When a background job prints lines awui cannot read, ask once how they count, then draw its progress bar without asking again." toggle>
                      <Switch label="Progress for unknown jobs" checked={draft.normalizerLiveProgress} disabled={!editable} onChange={(normalizerLiveProgress) => update({ normalizerLiveProgress })} />
                    </FormRow>
                    <FormRow row="normalizer-requests" label="Requests per hour" desc="For all chats together. One request is a page of output and a one-line answer; past the limit a row keeps its ordinary look.">
                      <input className="input settings-number" type="number" min={1} max={500} step={1} aria-label="Requests per hour" value={draft.normalizerRequestsPerHour} disabled={!editable} onChange={(e) => update({ normalizerRequestsPerHour: e.target.value })} />
                    </FormRow>
                  </>
                ) : null}
                {sourceIs("local-clef-flash", "command-code-jev", "jev", "workers-ai-clef-flash") ? (
                  <>
                    <FormRow row="normalizer-thresholds" label="How sure it must be" desc="From 0.05 to 1: that a card fits, and that it is a test run. Below either, the row keeps its ordinary look.">
                      <input className="input settings-number" type="number" min={0.05} max={1} step={0.05} aria-label="Minimum probability for a card" value={draft.normalizerMinChoiceProbability} disabled={!editable} onChange={(e) => update({ normalizerMinChoiceProbability: e.target.value })} />
                      <input className="input settings-number" type="number" min={0.05} max={1} step={0.05} aria-label="Minimum probability for the test question" value={draft.normalizerMinNoul} disabled={!editable} onChange={(e) => update({ normalizerMinNoul: e.target.value })} />
                    </FormRow>
                    <FormRow row="normalizer-cache" label="Remember answers" desc="The same output is not asked about twice in 7 days. Only the answer is kept, never the output." toggle>
                      <Switch label="Remember answers" checked={draft.normalizerCache} disabled={!editable} onChange={(normalizerCache) => update({ normalizerCache })} />
                    </FormRow>
                    <FormRow row="normalizer-timeout" label="Give up after" desc="Milliseconds, 100–5000. Empty uses 400 for your own server, 1000 for Workers AI and 2500 for Jev.">
                      <input className="input settings-number" type="number" min={100} max={5000} step={100} aria-label="Timeout in milliseconds" placeholder="default" value={draft.normalizerTimeoutMs} disabled={!editable} onChange={(e) => update({ normalizerTimeoutMs: e.target.value })} />
                    </FormRow>
                  </>
                ) : null}
                <div className="form-row is-stack" data-settings-row="normalizer-test" hidden={!shows("normalizer", "normalizer-test")}>
                  <span className="form-row-text">
                    <span className="form-label">Test the saved settings</span>
                    <span className="form-desc">
                      Sends one made-up example, never your own output, and shows what came back. Save first: it uses the settings as saved.
                    </span>
                  </span>
                  <div className="normalizer-test">
                    <button type="button" className="btn btn-small" disabled={!editable || normalizerTest?.busy === true} onClick={() => void testNormalizer()}>
                      Test
                    </button>
                    {normalizerTest?.busy ? <span className="form-desc">Testing…</span> : null}
                    {normalizerTest?.error ? (
                      <span className="notice notice-error" role="alert">
                        {normalizerTest.error}
                      </span>
                    ) : null}
                    {normalizerTest?.probe ? <span className="form-desc">{probeLine(normalizerTest.probe)}</span> : null}
                  </div>
                  <span className="form-desc" role="status">
                    {statusLine(normalizerTest?.probe?.status ?? null)}
                  </span>
                </div>
              </div>
            </section>

            <MemorySettings enabled={draft.memoryEnabled} dir={draft.memoryDir} saved={server} editable={editable} onChange={(change) => update(change)} onOpen={onOpenMemory} />
            <section className="form-section" id="settings-panel-agents" role="tabpanel" aria-labelledby="settings-agents" hidden={current !== "agents"}>
              <h3 id="settings-agents">Agents</h3>
              <p className="form-note">The limits behind it — tasks per chat, how deep delegation goes, the wall clock, the call and wake budgets — live in config.yml under orchestration.</p>
              <div className="form-card">
                <div className="form-row is-stack" data-settings-row="agent-list" hidden={!shows("agents", "agent-list")}>
                  <span className="form-row-text">
                    <span className="form-label">Your agents</span>
                    <span className="form-desc">The harnesses awui offers, in the order every menu shows them. Drag one by its grip (or press ↑/↓ on it) to move it; the first one on is where awui starts. One that is off is never started or probed and leaves every menu; a chat already running keeps going. Applies when saved, no restart.</span>
                  </span>
                  <AgentList
                    harnesses={arrangeHarnesses(arrangeHarnesses(harnesses, server?.harnessDefaultOrder ?? []), draft.harnessOrder)}
                    off={draft.harnessesOff}
                    disabled={!editable}
                    onOrder={(ids) => update({ harnessOrder: [...ids] })}
                    onToggle={(id, on) => update({ harnessesOff: [...setHarnessOn(harnesses.map((h) => h.id), draft.harnessesOff, id, on)] })}
                    launch={{
                      settings: Object.fromEntries((server?.values.harnessLaunch ?? []).map((s) => [s.id, s])),
                      drafts: draft.harnessLaunch,
                      issues: launchIssues,
                      editable: server?.launchEditable === true,
                      onChange: (id, next) => update({ harnessLaunch: { ...draft.harnessLaunch, [id]: next } }),
                    }}
                    onCheck={async (id) => {
                      const status = await api<HarnessStatus>(`/api/harnesses/${encodeURIComponent(id)}/check`, { method: "POST" }).catch(() => null);
                      if (status) onHarnessesSaved(harnesses.map((h) => (h.id === status.id ? status : h)));
                    }}
                  />
                  <label className="agent-check-every">
                    Check every
                    <input
                      className="input settings-number"
                      type="number"
                      min={0}
                      max={1440}
                      step={1}
                      aria-label="Check the agents every so many minutes"
                      value={draft.harnessCheckMinutes}
                      disabled={!editable}
                      onChange={(e) => update({ harnessCheckMinutes: e.target.value })}
                    />
                    minutes in the background (0 is never; a page still asks when it loads)
                  </label>
                  {draft.harnessOrder.length > 0 ? (
                    <button type="button" className="btn btn-small settings-add" disabled={!editable} onClick={() => update({ harnessOrder: [] })}>
                      Use the default order
                    </button>
                  ) : null}
                </div>
                <div className="form-row is-stack" data-settings-row="instances" hidden={!shows("agents", "instances")}>
                  <span className="form-row-text">
                    <span className="form-label">Instances</span>
                    <span className="form-desc">An agent started again under a name of its own, on a folder of its own: a second Claude Code account, a Codex with another home. Its sessions and sign-in live in that folder; once running, its gear above sets the rest of its launch. Applies after a restart.</span>
                  </span>
                  <InstanceList
                    rows={draft.harnessInstances}
                    harnesses={harnesses}
                    taken={[...harnesses.map((h) => h.id), ...draft.harnessInstances.map((row) => row.id), ...draft.acpAgents.map((row) => row.id)]}
                    editable={editable && server?.launchEditable === true}
                    issue={instanceIssue}
                    onChange={(rows) => update({ harnessInstances: rows })}
                    onAdd={(row, folder) => update({ harnessInstances: [...draft.harnessInstances, row], harnessLaunch: { ...draft.harnessLaunch, [row.id]: instanceLaunchDraft(row.of, folder) } })}
                  />
                </div>
              </div>
              <div className="form-card">
                <div className="form-row is-stack" data-settings-row="delegation-roles" hidden={!shows("agents", "delegation-roles")}>
                  <span className="form-row-text">
                    <span className="form-label">Delegation roles</span>
                    <span className="form-desc">Named starting points for a child: its description, harness, model and read-only access. Saved targets and prompts stay intact; applies when this server next reads its settings.</span>
                  </span>
                  <RoleList
                    roles={draft.orchestrationRoles}
                    saved={server?.values.orchestrationRoles ?? []}
                    harnesses={harnesses}
                    workspaceId={workspaceId}
                    editable={editable && server?.launchEditable === true}
                    issueFor={(index) => {
                      const role = draft.orchestrationRoles[index];
                      return role ? roleIssue(role, draft.orchestrationRoles, { policy: { allowedModels: draft.orchestrationAllowedModels.length > 0 ? draft.orchestrationAllowedModels : undefined, deniedModels: draft.orchestrationDeniedModels } }) : null;
                    }}
                    onChange={(orchestrationRoles) => update({ orchestrationRoles })}
                    undo={roleUndo}
                    onRemove={(undo) => { setRoleUndo(undo); update({ orchestrationRoles: draft.orchestrationRoles.filter((_, index) => index !== undo.at) }); }}
                    onUndo={() => {
                      if (!roleUndo) return;
                      const roles = [...draft.orchestrationRoles];
                      roles.splice(roleUndo.at, 0, roleUndo.role);
                      update({ orchestrationRoles: roles });
                      setRoleUndo(null);
                    }}
                  />
                </div>
              </div>
              <div className="form-card">
                <FormRow row="auto-resume" hidden={!shows("agents", "auto-resume")} label="Auto-resume interrupted runs" desc="Continue an interrupted run when you reopen its chat after a server restart. Turn this off to open the chat without sending a message." toggle>
                  <Switch label="Auto-resume interrupted runs" checked={draft.autoResume} disabled={!editable} onChange={(autoResume) => update({ autoResume })} />
                </FormRow>
                <FormRow row="suggest" hidden={!shows("agents", "suggest")} label="Suggest the next prompt" desc="After a run, the empty composer offers what you might ask next: Tab takes it, Escape puts it away. Each one is an extra request on your plan. Works with Claude Code and Codex; a Claude Code chat that is already open picks a change up when it is reopened." toggle>
                  <Switch label="Suggest the next prompt" checked={draft.promptSuggestions} disabled={!editable} onChange={(promptSuggestions) => update({ promptSuggestions })} />
                </FormRow>
                <FormRow row="model-scores" hidden={!shows("agents", "model-scores")} label="Score chart in Compare" desc="In a model menu, Compare also draws the harness's models by score and price. awui downloads Stencil's public model catalogue (catalog.stencil.so) at most once a day for it; nothing about you is sent." toggle>
                  <Switch label="Score chart in Compare" checked={draft.modelScores} disabled={!editable} onChange={(modelScores) => update({ modelScores })} />
                </FormRow>
                <FormRow row="delegate" hidden={!shows("agents", "delegate")} label="Agents delegate to other agents" desc="A chat's agent can hand a task to another agent chat, watch it, stop it, and read the result back. Off: no chat is given the tools." toggle>
                  <Switch label="Agents delegate to other agents" checked={draft.orchestrationEnabled} disabled={!editable} onChange={(orchestrationEnabled) => update({ orchestrationEnabled })} />
                </FormRow>
              </div>
              <FormRow row="allowed-models" hidden={!shows("agents", "allowed-models")} label="Allowed delegation models" desc="Optional, one full harness/model glob per line. Empty allows every harness and model. More specific modes cannot widen this ceiling." stack>
                <DelegationModelList
                  label="Allowed delegation models"
                  value={draft.orchestrationAllowedModels}
                  onChange={(orchestrationAllowedModels) => update({ orchestrationAllowedModels })}
                  disabled={!editable}
                  workspaceId={workspaceId}
                  harnesses={harnesses}
                  emptyLabel="All models allowed"
                />
              </FormRow>
              <FormRow row="denied-models" hidden={!shows("agents", "denied-models")} label="Denied delegation models" desc="Optional, one harness/model glob per line. Denial always wins, including over an allowed pattern." stack>
                <DelegationModelList
                  label="Denied delegation models"
                  value={draft.orchestrationDeniedModels}
                  onChange={(orchestrationDeniedModels) => update({ orchestrationDeniedModels })}
                  disabled={!editable}
                  workspaceId={workspaceId}
                  harnesses={harnesses}
                  emptyLabel="No models denied"
                />
              </FormRow>
              <div className="form-card">
                <div className="form-row is-stack" data-settings-row="agent-profiles" hidden={!shows("agents", "agent-profiles")}>
                  <span className="form-row-text">
                    <span className="form-label">Shared agent profiles</span>
                    <span className="form-desc">Named seats every room and delegation can use, in config.yml for every device: a harness, the model and thinking level it offers here, its permission mode, and a note a delegating model reads. An empty field is that harness's own default. Provider logins stay in each harness's own auth; a profile never holds one.</span>
                  </span>
                  {draft.agentProfiles.length > 0 ? (
                    <div className="agent-profiles">
                      {draft.agentProfiles.map((row, i) => (
                        <div className="agent-profile" key={i}>
                          <div className="agent-profile-row">
                            <input className="input" aria-label="Profile name" placeholder="e.g. reviewer" value={row.name} disabled={!editable} onChange={(e) => setAgentProfileRow(i, { name: e.target.value })} />
                            <input className="input" aria-label="Profile harness" placeholder="harness id (e.g. omp)" value={row.harness} disabled={!editable} onChange={(e) => setAgentProfileRow(i, { harness: e.target.value })} />
                            <input className="input" aria-label="Profile model" placeholder="provider/id (harness default)" value={row.model} disabled={!editable} onChange={(e) => setAgentProfileRow(i, { model: e.target.value })} />
                            <button type="button" className="ghost-icon" aria-label={`Remove ${row.name || "profile"}`} title="Remove profile" disabled={!editable} onClick={() => update({ agentProfiles: draft.agentProfiles.filter((_, j) => j !== i) })}>
                              <IconX size={14} />
                            </button>
                          </div>
                          <div className="agent-profile-row is-second">
                            <input className="input" aria-label="Profile thinking level" placeholder="thinking level (harness default)" value={row.thinking} disabled={!editable} onChange={(e) => setAgentProfileRow(i, { thinking: e.target.value })} />
                            <input className="input" aria-label="Profile permission mode" placeholder="permission mode (harness default)" value={row.permissionMode} disabled={!editable} onChange={(e) => setAgentProfileRow(i, { permissionMode: e.target.value })} />
                            <input className="input" aria-label="Profile note" placeholder="one line a delegating model reads" value={row.note} disabled={!editable} onChange={(e) => setAgentProfileRow(i, { note: e.target.value })} />
                          </div>
                        </div>
                      ))}
                    </div>
                  ) : (
                    <p className="form-empty">None yet.</p>
                  )}
                  <button type="button" className="btn btn-small settings-add" disabled={!editable} onClick={() => update({ agentProfiles: [...draft.agentProfiles, { name: "", harness: "", model: "", thinking: "", permissionMode: "", note: "" }] })}>
                    Add a shared profile
                  </button>
                </div>
              </div>
            </section>

            <section className="form-section" id="settings-panel-fallbacks" role="tabpanel" aria-labelledby="settings-tab-fallbacks" hidden={current !== "fallbacks"}>
              <FallbackSettings values={draft.fallbacks} harnesses={harnesses} workspaceId={workspaceId} editable={editable} active={current === "fallbacks"}
                shows={(row) => shows("fallbacks", row)} onChange={(fallbacks) => update({ fallbacks })} />
            </section>

            <section className="form-section" id="settings-panel-acp" role="tabpanel" aria-labelledby="settings-acp" hidden={current !== "acp"}>
              <AcpAgentsSection values={draft.acpAgents} harnesses={harnesses} editable={editable} savedIds={savedAcpIds} icons={iconOverrides} lateRows={() => setLateRows((n) => n + 1)} onMark={changeHarnessMark} onChange={(patch) => update({ acpAgents: patch })} />
            </section>

            <section className="form-section" id="settings-panel-desktop" role="tabpanel" aria-labelledby="settings-desktop" hidden={current !== "desktop"}>
              <h3 id="settings-desktop">Desktop app</h3>
              <div className="form-card">
                <FormRow
                  row="background"
                  hidden={!shows("desktop", "background")}
                  label="Keep running in the background"
                  desc="Closing the window hides it to the tray, so finished runs and approvals still notify you. Quit from the tray or with Ctrl+Q. Off: closing the window quits the app."
                  toggle
                >
                  <Switch label="Keep running in the background" checked={draft.desktopBackground} disabled={!editable} onChange={(desktopBackground) => update({ desktopBackground })} />
                </FormRow>
              </div>
            </section>

            <section className="form-section" id="settings-panel-network" role="tabpanel" aria-labelledby="settings-network" hidden={current !== "network"}>
              <h3 id="settings-network">Network and sign-in</h3>
              <p className="form-note">Takes effect when the server restarts.</p>
              <div className="form-card">
                <FormRow row="host" hidden={!shows("network", "host")} label="Listen on" desc={draft.host === "0.0.0.0" ? "Every network this machine is on (0.0.0.0); other devices sign in." : "This machine only (127.0.0.1): no sign-in needed here."}>
                  <Segmented<Draft["host"]>
                    label="Listen on"
                    value={draft.host}
                    disabled={field("host")}
                    options={[
                      { value: "127.0.0.1", label: "This machine", title: "127.0.0.1" },
                      { value: "0.0.0.0", label: "All networks", title: "0.0.0.0, with sign-in" },
                    ]}
                    onChange={(host) => update({ host })}
                  />
                </FormRow>
                <FormRow row="port" hidden={!shows("network", "port")} label="Port">
                  <input className="input settings-port" aria-label="Port" inputMode="numeric" disabled={field("port")} value={draft.port} onChange={(e) => update({ port: e.target.value.replace(/\D/g, "") })} />
                </FormRow>
                <FormRow row="username" hidden={!shows("network", "username")} label="Username" desc="For signing in from other devices.">
                  <input className="input" aria-label="Username" autoComplete="username" disabled={field("username")} value={draft.username} onChange={(e) => update({ username: e.target.value })} />
                </FormRow>
                <FormRow row="password" hidden={!shows("network", "password")} label="Password" desc={server?.values.hasPassword ? "Set. Type a new one to change it." : "Not set."}>
                  <input
                    className="input"
                    type="password"
                    aria-label="Password"
                    autoComplete="new-password"
                    disabled={field("hasPassword") || draft.removePassword}
                    placeholder={server?.values.hasPassword ? "••••••••" : "Not set"}
                    value={draft.password}
                    onChange={(e) => update({ password: e.target.value })}
                  />
                </FormRow>
                {server?.values.hasPassword && editable && !overridden("hasPassword") ? (
                  <FormRow row="remove-password" hidden={!shows("network", "remove-password")} label="Remove the password from config.yml" desc="Other devices can no longer sign in with it." toggle>
                    <Switch label="Remove the password from config.yml" checked={draft.removePassword} onChange={(removePassword) => update({ removePassword, password: "" })} />
                  </FormRow>
                ) : null}
              </div>
            </section>

            <section className="form-section" id="settings-panel-access" role="tabpanel" aria-labelledby="settings-access" hidden={current !== "access"}>
              <h3 id="settings-access">Folders and access</h3>
              <p className="form-note">One per line. Takes effect when the server restarts.</p>
              <div className="form-card">
                <FormRow row="roots" hidden={!shows("access", "roots")} label="Workspace roots" desc="The folders projects may be opened in." stack>
                  <textarea
                    className="input"
                    aria-label="Workspace roots"
                    rows={2}
                    disabled={field("workspaceRoots")}
                    placeholder="Your home folder"
                    value={draft.workspaceRoots}
                    onChange={(e) => update({ workspaceRoots: e.target.value })}
                  />
                </FormRow>
                <FormRow row="hosts" hidden={!shows("access", "hosts")} label="Allowed hosts" desc="Names this server answers to besides localhost." stack>
                  <textarea
                    className="input"
                    aria-label="Allowed hosts"
                    rows={2}
                    disabled={field("allowedHosts")}
                    placeholder="e.g. machine.tailnet.ts.net"
                    value={draft.allowedHosts}
                    onChange={(e) => update({ allowedHosts: e.target.value })}
                  />
                </FormRow>
                <FormRow row="tailscale" hidden={!shows("access", "tailscale")} label="Allowed Tailscale users" desc="Empty lets anyone on the tailnet who signs in." stack>
                  <textarea
                    className="input"
                    aria-label="Allowed Tailscale users"
                    rows={2}
                    disabled={field("allowedTailscaleUsers")}
                    placeholder="one login per line"
                    value={draft.allowedTailscaleUsers}
                    onChange={(e) => update({ allowedTailscaleUsers: e.target.value })}
                  />
                </FormRow>
              </div>
              {server && server.envOverrides.length > 0 ? (
                <p className="form-note">Set by the environment, so config.yml cannot change: {server.envOverrides.join(", ")}.</p>
              ) : null}
            </section>

            <InvitationsPanel current={current} />
            <ComputersPanel current={current} />
          </form>
        )}

        {awui ? (
          <section className="form-section" id="settings-panel-awui" role="tabpanel" aria-labelledby="settings-awui" hidden={current !== "awui"}>
            <h3 id="settings-awui">Awui harness</h3>
            <p className="form-note">The providers the read-only Awui chat can call, kept in its own agent folder.</p>
            <div className="form-card">
              <FormRow
                row="share"
                hidden={!shows("awui", "share")}
                label="Share Pi's login"
                desc={
                  awui.piLogin
                    ? "Use what your terminal pi is logged into. Pi's providers are copied in when you turn it on; ones you set here stay as they are."
                    : "No pi login found (~/.pi/agent/auth.json): log into pi first to share it."
                }
                toggle
              >
                <Switch label="Share Pi's login" checked={awui.shareAuth} disabled={!awui.piLogin || awui.busy} onChange={(shareAuth) => editAwui({ ...awui, shareAuth })} />
              </FormRow>
              <div className="form-row is-stack" data-settings-row="providers" hidden={!shows("awui", "providers")}>
                <span className="form-row-text">
                  <span className="form-label">Providers</span>
                  <span className="form-desc">Leave a key blank to keep the stored one; type - to clear it.</span>
                </span>
                {awui.rows.length > 0 ? (
                  <div className="awui-providers">
                    {awui.rows.map((r, i) => (
                      <div className="awui-provider" key={i}>
                        <input className="input" aria-label="Provider name" placeholder="name (e.g. litellm)" value={r.name} onChange={(e) => setAwuiRow(i, { name: e.target.value })} />
                        <input className="input" aria-label="Base URL" placeholder="http://host:8085/v1" value={r.baseUrl} onChange={(e) => setAwuiRow(i, { baseUrl: e.target.value })} />
                        <input className="input" aria-label="API kind" placeholder="openai-completions" value={r.api} onChange={(e) => setAwuiRow(i, { api: e.target.value })} />
                        <input className="input" type="password" aria-label="API key" autoComplete="new-password" placeholder={r.hadKey ? "Set (type to change)" : "No key"} value={r.apiKey} onChange={(e) => setAwuiRow(i, { apiKey: e.target.value })} />
                        <button type="button" className="ghost-icon" aria-label={`Remove ${r.name || "provider"}`} title="Remove provider" onClick={() => editAwui({ ...awui, rows: awui.rows.filter((_, j) => j !== i) })}>
                          <IconX size={14} />
                        </button>
                      </div>
                    ))}
                  </div>
                ) : (
                  <p className="form-empty">None yet{awui.shareAuth ? "" : ": add one, or share Pi's login above"}.</p>
                )}
              </div>
            </div>
            {awui.error ? (
              <p className="notice notice-error" role="alert">
                {awui.error}
              </p>
            ) : null}
          </section>
        ) : null}
        {/* Read-only, and outside the form: it has nothing to save. It asks for the search index again once its rows arrive. */}
        <ConnectorsPanel current={current} onLoaded={() => setLateRows((n) => n + 1)} />
      </div>

      {/* The bar under both panes: what the form's state says, and the one Save for the section that is open. */}
      <div className="settings-bar">
        {draft && error ? (
          <p className="notice notice-error" role="alert">
            {error}
          </p>
        ) : null}
        {server && server.restartPending.length > 0 ? (
          <div className="settings-restart" role="status">
            <span>Saved; takes effect after a restart: {pendingText}.</span>
            {server.canRestart && server.editable ? (
              <button type="button" className="btn btn-small" disabled={restarting} onClick={() => void restart()}>
                {restarting ? "Restarting…" : "Restart server"}
              </button>
            ) : (
              <span className="muted">Restart the server to apply.</span>
            )}
          </div>
        ) : null}
        <div className={`settings-bar-row${(current === "awui" && awui ? awuiFace : editable ? formFace : "idle") !== "idle" ? " has-save-face" : ""}`}>
          <span className="settings-version">awui v{version}</span>
          {current === "invites" || current === "computers" || current === "connectors" ? null : current === "awui" && awui ? (
            <>
              <span className="settings-foot-state" role="status">
                {awui.busy ? "Saving…" : awuiFace === "failed" ? "Couldn't save." : awui.saved ? "Saved." : ""}
              </span>
              <button type="button" className="btn btn-small btn-ghost" onClick={() => editAwui({ ...awui, rows: [...awui.rows, { name: "", baseUrl: "", api: "openai-completions", apiKey: "", hadKey: false }] })}>
                <IconPlus size={13} /> Add provider
              </button>
              <SaveButton face={awuiFace} onClick={() => void saveAwui()} />
            </>
          ) : editable ? (
            <>
              <span className={`settings-foot-state${dirty ? " is-dirty" : ""}`} role="status">
                {saving ? "Saving…" : formFace === "failed" ? "Couldn't save." : dirty ? "Unsaved changes" : saved ? "Saved." : ""}
              </span>
              <button type="button" className="btn btn-small btn-ghost" disabled={!dirty || saving} onClick={discard}>
                Discard
              </button>
              <SaveButton face={formFace} form="settings-form" disabled={!dirty} />
            </>
          ) : null}
        </div>
      </div>
    </Dialog>
  );
}

const WIDTH_NOTE: Record<ChatWidth, string> = {
  comfortable: "A 960px column, easy to read.",
  wide: "A 1400px column, for wide code and tables.",
  full: "The whole pane, edge to edge.",
};
