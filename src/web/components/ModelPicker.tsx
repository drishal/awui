// Searchable model picker anchored to the composer's model pill (DeepSeek
// Harness's composer seat), with Hermes's "Current" line and OpenCode-style
// matching plus recents. Combobox + listbox semantics; on phones it opens as
// a bottom sheet.
//
// It pours out of its chip (model-pour.ts), one highlight glides between its rows and a search slides them to their
// new places (model-flow.ts). A strip of filters narrows a long catalogue to a provider or to the person's own lists;
// what a row says is ModelRow.tsx's.
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type RefObject, type ReactNode } from "react";
import { createPortal } from "react-dom";
import type { ModelInfo } from "../../shared/protocol.js";
import { useDismiss, useLeave } from "../hooks.js";
import { IconChevronDown, IconChevronLeft, IconChevronRight, IconEye, IconEyeOff, IconRefresh, IconSearch, IconSpark, Spinner } from "../icons.js";
import { levelTitle } from "../config-summary.js";

import { groupModels, compareModels, type ModelGroup } from "../model-search.js";
import { reveal, useRowFlow, useRowHighlight } from "../model-flow.js";
import { usePour } from "../model-pour.js";
import { modelFilters, sameNames } from "../model-rows.js";
import { modelFrontier, scoreWords, type FrontierPoint } from "../../shared/model-frontier.js";
import { useModelScores } from "../model-scores.js";
import { addCustomModel, applyModelPrefs, customModelInfo, isModelKey, removeCustomModel, toggleFavoriteModel, toggleHiddenModel } from "../../shared/model-prefs.js";
import { saveModelPrefs, useModelPrefs, useModelPrefsEditable } from "../model-prefs.js";
import { usePopupMorph } from "../model-morph.js";
import { motionOff } from "../morph.js";
import { useSideScroll } from "../side-scroll.js";
import { load, save } from "../storage.js";
import { EffortSlider } from "./EffortSlider.js";
import { Collapse } from "./Collapse.js";
import { FrontierChart } from "./FrontierChart.js";
import { ModelFoot, ModelRow, type RowActs } from "./ModelRow.js";
import { SlidingIndicator } from "./SlidingIndicator.js";
import { harnessColor } from "../harness-colors.js";
import { rememberChoice, useChoiceLanding } from "../choice-morph.js";

/** A start-level stop's words: no level at all is the model's own default. */
const startLevelTitle = (level: string): string => (level === "" ? "Model default" : levelTitle(level));

const MAX_RECENT = 5;

interface Section extends ModelGroup {
  label?: string;
  kind?: "hidden" | "add";
  /** What tells a row from its namesake, by key. */
  from?: Record<string, string>;
}

/** A list that mixes providers says each row's own. */
const fromProviders = (models: ModelInfo[]): Record<string, string> => Object.fromEntries(models.map((m) => [m.key, m.providerName ?? m.provider]));

/** Visible vertical band for a popover under `el`: the viewport cut by any clipping ancestor. */
export function clipBand(el: HTMLElement): { top: number; bottom: number } {
  let top = 0;
  let bottom = window.innerHeight;
  for (let p = el.parentElement; p; p = p.parentElement) {
    if (/(auto|scroll|hidden|clip)/.test(getComputedStyle(p).overflowY)) {
      const r = p.getBoundingClientRect();
      top = Math.max(top, r.top);
      bottom = Math.min(bottom, r.bottom);
    }
  }
  return { top, bottom };
}

function shortName(name: string): string {
  return name.length > 28 ? `${name.slice(0, 27)}…` : name;
}

/** A provider group's heading: its display name when it has one (Hermes's MoA), else the slug. */
function providerLabel(section: { provider: string; models: ModelInfo[] }): string {
  return section.models[0]?.providerName ?? section.provider;
}

export function ModelPicker({
  models,
  current,
  defaultModel = null,
  harnessId,
  disabled,
  loading = false,
  onSelect,
  onRefresh,
  emptyLabel = "No model",
  triggerLabel,
  triggerAriaLabel,
  header,
  levels,
  thinking,
  onThinking,
  dismiss,
  listAction,
}: {
  models: ModelInfo[];
  current: string | null;
  /** The harness's own default (the start screen), named on the chip when `current` is null. */
  defaultModel?: { model: string; thinkingLevel: string | null } | null;
  harnessId: string;
  disabled: boolean;
  /** The harness has not said which model the chat is on yet: the chip reads "Loading…" instead of "No model". */
  loading?: boolean;
  onSelect: (key: string) => void;
  /** Re-read the harness's models (new local servers, catalogs, config edits). */
  onRefresh: () => Promise<void>;
  /** The chip's words with nothing picked yet (the start screen: the harness's own default). */
  emptyLabel?: string;
  triggerLabel?: string;
  /** Accessible name for the trigger when the visible label is not enough. */
  triggerAriaLabel?: string;
  /** A row above the search (Board's harness chips): the caller switches catalogs from inside the picker. */
  header?: ReactNode;
  /** The thinking levels the harness exposes for the chosen model: a footer to pick one, never free text. */
  levels?: string[];
  thinking?: string;
  onThinking?: (level: string) => void;
  /** A count a screen bumps to close this menu from outside (the start screen's send dismisses its chips). */
  dismiss?: number;
  /** An extra row above the list (e.g. "All models of this harness"). Selecting it closes the picker. */
  listAction?: { label: string; onSelect: () => void };
}) {
  const [open, setOpen] = useState(false);
  const dismissed = useRef(dismiss);
  // Closing furls the panel back into the chip for a moment before it goes (see .model-pop.is-leaving).
  const { render: showPop, leaving } = useLeave(open);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  // Compare models: the same catalogue ordered by favorites instead of the search rank.
  const [comparing, setComparing] = useState(false);
  // The strip's choice; every visit starts on All, so a filter forgotten yesterday never hides a model today.
  const [filter, setFilter] = useState("all");
  /** The list's height when a search began: the panel keeps its size while the rows in it come and go. */
  const [held, setHeld] = useState<number | null>(null);
  // The harness's model prefs for every device (config.yml's `models:`): favorites first, hidden ones apart, custom ones added.
  const prefs = useModelPrefs(harnessId);
  const prefsEditable = useModelPrefsEditable();
  const favorites = prefs.favorites;
  const [showHidden, setShowHidden] = useState(false);
  const [prefsError, setPrefsError] = useState<string | null>(null);
  const [place, setPlace] = useState<{ below: boolean; maxHeight: number }>({ below: false, maxHeight: 520 });
  const wrap = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const compareToggle = useRef<HTMLButtonElement>(null);
  const refreshButton = useRef<HTMLButtonElement>(null);
  const [refreshing, setRefreshing] = useState(false);
  const listId = useId();
  const recentKey = `recentModels.${harnessId}`;
  // The current and default model always show, hidden or not: the chip must be able to say what is chosen.
  const shaped = useMemo(() => applyModelPrefs(models, prefs, [current, defaultModel?.model]), [models, prefs, current, defaultModel?.model]);
  const allModels = shaped.shown;
  const savePrefs = (next: typeof prefs) => {
    setPrefsError(null);
    void saveModelPrefs(harnessId, next).then((error) => setPrefsError(error));
  };
  // Nothing picked: show the harness's own default's name (and its reasoning share) when it said one,
  // not the bare "Default model". The pick list still opens on the real default and the user picks first.
  const effectiveKey = current ?? defaultModel?.model ?? null;
  const currentModel = allModels.find((m) => m.key === effectiveKey);
  // A virtual provider (MoA) needs its name here: its preset alone ("default") says nothing.
  const nameLabel = currentModel ? (currentModel.providerName ? `${currentModel.providerName} · ${currentModel.name}` : currentModel.name) : null;
  // The levels the footer offers: the chosen model's own when it lists them (omp's per-model efforts), else the harness's.
  const footerLevels = currentModel?.levels?.length ? currentModel.levels : (levels ?? []);
  // The reasoning word: a level picked in this picker's own footer (the start screen) says itself; with none, only
  // the harness's own default names its level. A chat's chip leaves the level to its own Thinking row.
  const reasoningLabel = onThinking && thinking ? levelTitle(thinking) : !current && currentModel?.reasoning && defaultModel?.thinkingLevel ? levelTitle(defaultModel.thinkingLevel) : null;
  const label = nameLabel ? (reasoningLabel ? `${nameLabel} · ${reasoningLabel}` : nameLabel) : (current ?? (loading ? "Loading…" : emptyLabel));
  const chipLabel = triggerLabel ?? shortName(label);
  const chipLabelRef = useRef<HTMLSpanElement>(null);
  const picked = useRef<string | null>(null);
  // Refs don't cause renders: claims vanish only if another model becomes authoritative, and reduced motion is already handled by landTitle.
  const claimed = useRef<string | null>(null);
  const landingId = picked.current === effectiveKey && claimed.current !== effectiveKey ? effectiveKey : null;
  useChoiceLanding(landingId, chipLabelRef);

  // A typed `provider/id` no model has: a row that adds it as a custom model and picks it.
  const typedKey = query.trim();
  const addKey = prefsEditable && isModelKey(typedKey) && !models.some((m) => m.key === typedKey) && !prefs.custom.some((c) => c.key === typedKey) ? typedKey : null;
  const recentModels = useMemo(
    () =>
      showPop
        ? load<string[]>(recentKey, [])
            .filter((k) => k !== current && !favorites.includes(k))
            .map((k) => allModels.find((m) => m.key === k))
            .filter((m): m is ModelInfo => m !== undefined)
            .slice(0, MAX_RECENT)
        : [],
    [showPop, allModels, current, recentKey, favorites],
  );
  const favored = useMemo(() => allModels.filter((m) => m.favorite), [allModels]);
  const filters = useMemo(() => (showPop ? modelFilters(allModels, favored.length, recentModels.length, current) : []), [showPop, allModels, favored, recentModels, current]);
  // A filter whose list has gone (the last favorite unstarred) is All again.
  const chosen = Math.max(0, filters.findIndex((f) => f.id === filter));
  const filterId = filters[chosen]?.id ?? "all";
  const within = useMemo(
    () => (filterId === "favorites" ? favored : filterId === "recent" ? recentModels : filterId === "all" ? allModels : allModels.filter((m) => `provider:${m.provider}` === filterId)),
    [filterId, favored, recentModels, allModels],
  );
  const sections = useMemo<Section[]>(() => {
    if (!showPop) return [];
    const add: Section[] = addKey ? [{ provider: "Add", label: "Add a model", models: [customModelInfo({ key: addKey })], kind: "add" }] : [];
    const hidden = showHidden && filterId === "all" && shaped.hidden.length > 0 ? groupModels(shaped.hidden, query, null).flatMap((g) => g.models) : [];
    const hiddenSection: Section[] = hidden.length > 0 ? [{ provider: "Hidden", models: hidden, kind: "hidden", from: fromProviders(hidden) }] : [];
    const groups: Section[] = groupModels(within, query, current).map((g) => ({ ...g, from: sameNames(g.models) }));
    if (query.trim() || filterId.startsWith("provider:")) return [...add, ...groups, ...hiddenSection];
    const own = (label: string, models: ModelInfo[]): Section[] => (models.length > 0 ? [{ provider: label, models, from: fromProviders(models) }] : []);
    if (filterId === "favorites") return own("Favorites", favored);
    if (filterId === "recent") return own("Recent", recentModels);
    return [...own("Favorites", favored), ...own("Recent", recentModels), ...groups, ...hiddenSection];
  }, [showPop, within, filterId, favored, recentModels, shaped.hidden, showHidden, query, current, addKey]);
  const flat = useMemo(() => sections.flatMap((s) => s.models), [sections]);

  // The compare list: the same catalogue, favorites first, filtered by the same
  // search. The favourite button stays usable when nothing matches.
  const compareFlat = useMemo(
    () => (comparing ? compareModels(within, query, favorites) : []),
    [comparing, within, query, favorites],
  );
  const compareFrom = useMemo(() => sameNames(compareFlat), [compareFlat]);
  const rows = comparing ? compareFlat : flat;
  // Compare's chart (config.yml's `model_scores`): the listed models the catalogue scores. One dot compares nothing.
  const scores = useModelScores(showPop && comparing);
  const frontier = useMemo(() => modelFrontier(compareFlat, scores).points, [compareFlat, scores]);
  // A short pane keeps its room for the list.
  const charted = comparing && frontier.length > 1 && place.maxHeight >= 380;
  const scored = useMemo(() => new Map(frontier.flatMap((point) => point.models.map((key) => [key, scoreWords(point)] as const))), [frontier]);
  /** Each model once: a favorite is listed in its own group and in its provider's. */
  const counted = useMemo(() => new Set(rows.map((m) => m.key)).size, [rows]);

  const close = (refocus = true) => {
    if (!open) return;
    setQuery("");
    if (refocus) trigger.current?.focus();
    setOpen(false);
  };
  // Opened from the start screen, this menu closes when its send bumps the count: the swap is the dismissal.
  useEffect(() => {
    if (dismiss === undefined || dismiss === dismissed.current) return;
    dismissed.current = dismiss;
    setQuery("");
    setOpen(false);
  }, [dismiss]);
  /** Open the picker, with `text` already typed into its search. */
  const openWith = (text: string) => {
    setQuery(text);
    setFilter("all");
    setHeld(null);
    setOpen(true);
  };

  const choose = (model: ModelInfo, source?: HTMLElement | null) => {
    // The Add row: saved as a custom model first, so the chip can name it once the harness takes it.
    if (model.key === addKey) savePrefs(addCustomModel(prefs, { key: model.key }));
    const recent = [model.key, ...load<string[]>(recentKey, []).filter((k) => k !== model.key)].slice(0, 8);
    save(recentKey, recent);
    rememberChoice(model.key, source?.querySelector<HTMLElement>(".model-name") ?? null);
    picked.current = model.key;
    // The composer's chip closes on a pick; Board's combined chip stays open so the thinking
    // levels of the newly chosen model can be set in the same visit.
    if (onThinking === undefined) close();
    if (model.key !== current) onSelect(model.key);
    // A level the new model does not take would be refused when the chat starts: back to the model's default.
    const next = model.levels?.length ? model.levels : (levels ?? []);
    if (onThinking && thinking && !next.includes(thinking)) onThinking("");
  };

  // Reserve a twelve-pixel band above the card so even a populated catalogue leaves the
  // prompt and its controls visible; otherwise it grows upward to the trigger at full size.
  useLayoutEffect(() => {
    if (!open || !trigger.current) return;
    const composer = trigger.current.closest<HTMLElement>(".composer-pickers")?.closest<HTMLElement>(".composer");
    const rect = (composer ?? trigger.current).getBoundingClientRect();
    const band = clipBand(trigger.current);
    const card = composer?.querySelector<HTMLElement>(".composer-card")?.getBoundingClientRect();
    // With no card to stand clear of, the panel ends just over its chip: its top still keeps eight pixels to the pane's edge.
    const above = (card?.top ?? rect.top - 10) - band.top - 8;
    const below = band.bottom - rect.bottom - 16;
    // Side selection is from the chip, just like its CSS anchor. In the composer there is
    // deliberately no room below the card, so the model opens upward beside its own chip.
    const useBelow = !composer && above < 280 && below > above;
    const room = useBelow ? below : above;
    // Inside a dialog the measured placement (model-morph) owns the height: it knows the sheet's head and the pane a
    // Settings section scrolls in, and it sets the panel's own max-height. A second guess here would only fight it,
    // so the stylesheet's plain cap stays until that measurement lands.
    const measured = trigger.current.closest(".dialog-body") !== null;
    setPlace({ below: useBelow, maxHeight: measured ? 520 : Math.max(120, room) });
    // On the harness's own default, that model is the one in use.
    const start = rows.findIndex((m) => m.key === effectiveKey);
    // Typed ahead, the first match is the one Enter takes; opened plain, the current model is.
    setActive(start >= 0 && !query ? start : 0);
    // Focusing the search must not scroll the pane under the menu: a Settings section would jump to reveal a field
    // the placement is about to move anyway.
    input.current?.focus({ preventScroll: true });
    input.current?.setSelectionRange(query.length, query.length);
    if (start >= 0 && !query) middle.current = true;
    // Runs only when the picker opens.
  }, [open]);

  const pop = useRef<HTMLDivElement>(null);
  const shell = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const face = useRef<HTMLDivElement>(null);
  const strip = useRef<HTMLDivElement>(null);
  // A phone sheet is portaled out of the trigger. Count it as inside, or its own
  // pointer-down closes the sheet before the tap can choose a model (as AgentPicker does).
  const reach = useMemo<RefObject<HTMLElement | null>>(() => ({ get current() { return { contains: (node: Node | null) => !!(wrap.current?.contains(node) || pop.current?.contains(node)) } as HTMLElement; } }), []);
  // Every composer picker contracts to its actual trigger; measurements are taken in the panel's
  // own local space, regardless of whether its containing block is a card, a phone sheet or a page.
  usePopupMorph(trigger, pop, showPop, leaving, true);
  usePour(trigger, pop, shell, body, showPop, leaving);

  /** The next highlight brings its row into view (a key moved it), or into the middle (the list just opened). A pointer's does neither: a row must not move under it. */
  const follow = useRef(true);
  const middle = useRef(false);
  useRowHighlight(face, showPop && rows.length > 0 ? `${listId}-opt-${active}` : null, rows);
  const mark = useRowFlow(list, `${filterId}\n${query}\n${comparing}`);
  useLayoutEffect(() => {
    const row = open ? document.getElementById(`${listId}-opt-${active}`) : null;
    if (row && list.current && follow.current) reveal(list.current, row, middle.current);
    if (row) middle.current = false;
  }, [open, active, listId]);
  // The chart takes its room from the list as it unfolds: a highlight that was brought into view stays there.
  useLayoutEffect(() => {
    const box = list.current;
    if (!charted || !box) return;
    const watch = new ResizeObserver(() => {
      const row = document.getElementById(`${listId}-opt-${active}`);
      if (row && follow.current) reveal(box, row, false);
    });
    watch.observe(box);
    return () => watch.disconnect();
  }, [charted, active, listId]);
  /** Change what is listed: the rows slide, the panel keeps its size, and the first row is the one Enter takes. */
  const relist = (change: () => void) => {
    mark();
    if (held === null && list.current) setHeld(list.current.offsetHeight);
    follow.current = true;
    change();
    setActive(0);
  };
  const pickFilter = (id: string, focus = false) => {
    if (id !== filterId) relist(() => setFilter(id));
    if (focus) requestAnimationFrame(() => strip.current?.querySelector<HTMLElement>('[aria-pressed="true"]')?.focus());
  };
  const more = useSideScroll(strip, open ? filters.map((f) => `${f.label} ${f.count}`).join() : null);
  // The strip scrolls its own chosen filter into view, clear of the buttons at its ends, and nothing behind it.
  useLayoutEffect(() => {
    const el = strip.current;
    const chip = el?.querySelector<HTMLElement>('[aria-pressed="true"]');
    if (!el || !chip) return;
    const [left, right] = [chip.offsetLeft - 48, chip.offsetLeft + chip.offsetWidth + 48];
    if (left < el.scrollLeft) el.scrollTo({ left, behavior: motionOff() ? "auto" : "smooth" });
    else if (right > el.scrollLeft + el.clientWidth) el.scrollTo({ left: right - el.clientWidth, behavior: motionOff() ? "auto" : "smooth" });
  }, [filterId]);

  // Pointerdown outside dismisses without stealing its target's focus. Escape belongs to the
  // search/refresh keys below: they close once and restore the exact invoking chip.
  useDismiss(reach, open, () => close(false), { escape: true, escapeFocus: () => trigger.current?.focus() });

  const onKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key.startsWith("Arrow") || e.key.startsWith("Page")) follow.current = true;
    switch (e.key) {
      case "ArrowDown":
        e.preventDefault();
        setActive((i) => Math.min(i + 1, rows.length - 1));
        break;
      case "ArrowUp":
        e.preventDefault();
        setActive((i) => Math.max(i - 1, 0));
        break;
      case "PageDown":
        e.preventDefault();
        setActive((i) => Math.min(i + 8, rows.length - 1));
        break;
      case "PageUp":
        e.preventDefault();
        setActive((i) => Math.max(i - 8, 0));
        break;
      case "Enter": {
        e.preventDefault();
        const model = rows[active];
        if (model) choose(model, document.getElementById(`${listId}-opt-${active}`));
        break;
      }
      case "Escape":
        e.preventDefault();
        close();
        break;
      case "Tab":
        // Tab reaches the compare toggle, then the refresh button; past them, the picker closes.
        if (!e.shiftKey && compareToggle.current) {
          e.preventDefault();
          compareToggle.current.focus();
        } else close(false);
        break;
      default:
        break;
    }
  };

  const acts = useRef<RowActs>(null!);
  acts.current = {
    hover: (i) => {
      follow.current = false;
      setActive(i);
    },
    choose,
    favorite: (model) => savePrefs(toggleFavoriteModel(prefs, model.key)),
    hide: (model) => savePrefs(model.custom ? removeCustomModel(prefs, model.key) : toggleHiddenModel(prefs, model.key)),
  };
  /** Tab from the last control, or past it: the chosen filter when there is a strip, else out of the picker. */
  const toStrip = () => {
    const chip = strip.current?.querySelector<HTMLElement>('[aria-pressed="true"]');
    if (chip) chip.focus();
    else close(false);
    return chip !== null && chip !== undefined;
  };

  /** A dot's row: the first the list holds of that model. */
  const rowOf = (point: FrontierPoint) => compareFlat.findIndex((model) => point.models.includes(model.key));
  const pointTo = (point: FrontierPoint) => {
    follow.current = true;
    setActive(rowOf(point));
  };

  let index = -1;
  // On a phone the sheet is portaled out of the pane/dialog so position:fixed is not trapped by Settings' transform/mask.
  const viewportSheet = showPop && typeof window !== "undefined" && window.matchMedia("(max-width: 819px)").matches;
  const sheetHost = viewportSheet ? (wrap.current?.closest("dialog") ?? document.body) : null;
  return (
    <div className="model-picker" ref={wrap}>
      <button
        ref={trigger}
        type="button"
        className="pill-trigger model-trigger"
        style={harnessColor(harnessId)}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={triggerAriaLabel ?? (triggerLabel ? triggerLabel : `Model: ${label}`)}
        title={currentModel ? `${currentModel.name} · ${currentModel.providerName ?? currentModel.provider}` : label}
        disabled={disabled || (models.length === 0 && header === undefined && listAction === undefined)}
        data-testid="model-picker"
        onClick={() => (open && !leaving ? close() : openWith(""))}
        onKeyDown={(e) => {
          // Type-ahead: a letter typed on the focused chip opens the list with it already searched.
          if (open || e.ctrlKey || e.metaKey || e.altKey || e.key.length !== 1 || e.key === " ") return;
          e.preventDefault();
          openWith(e.key);
        }}
      >
        <span ref={chipLabelRef} className="pill-label">{chipLabel}</span>
        <IconChevronDown size={12} />
      </button>
      {showPop ? (() => {
        const sheet = (
          <>
            <div className={`model-backdrop${leaving ? " is-leaving" : ""}`} aria-hidden="true" onClick={() => close(false)} />
            <div
              ref={pop}
              className={`model-pop model-panel${place.below ? " is-below" : ""}${leaving ? " is-leaving" : ""}`}
              role="dialog"
              aria-label="Choose a model"
              style={{ ["--pop-max-h" as string]: `${Math.min(charted ? 660 : 520, place.maxHeight)}px` }}
            >
            <div ref={shell} className="model-shell" aria-hidden="true" />
            <div ref={body} className="model-body">
            {header}
            <div className="model-search">
              <IconSearch size={16} />
              <input
                ref={input}
                role="combobox"
                aria-expanded="true"
                aria-controls={listId}
                aria-autocomplete="list"
                aria-activedescendant={rows.length > 0 ? `${listId}-opt-${active}` : undefined}
                aria-label="Search models"
                placeholder="Search models"
                autoComplete="off"
                spellCheck={false}
                value={query}
                onChange={(e) => {
                  const text = e.target.value;
                  relist(() => setQuery(text));
                }}
                onKeyDown={onKeyDown}
              />
              <span className="model-count" aria-live="polite">
                {counted} {counted === 1 ? "model" : "models"}
              </span>
              <button
                ref={compareToggle}
                type="button"
                className={`model-compare-toggle${comparing ? " is-on" : ""}`}
                aria-pressed={comparing}
                aria-label="Compare models"
                title="Compare models"
                onClick={() => {
                  relist(() => setComparing(!comparing));
                  // The other list starts on the model in use too, as opening the picker does.
                  const start = query ? -1 : (comparing ? flat : compareModels(within, query, favorites)).findIndex((m) => m.key === effectiveKey);
                  if (start >= 0) {
                    middle.current = true;
                    setActive(start);
                  }
                }}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    e.preventDefault();
                    close();
                  } else if (e.key === "Tab") {
                    // Shift+Tab back to the search; Tab on to the refresh button, then the strip of filters.
                    if (e.shiftKey) {
                      e.preventDefault();
                      input.current?.focus();
                    } else if (refreshButton.current && !refreshButton.current.disabled) {
                      e.preventDefault();
                      refreshButton.current.focus();
                    } else if (toStrip()) e.preventDefault();
                  }
                }}
              >
                Compare
              </button>
              <button
                ref={refreshButton}
                type="button"
                className="icon-btn model-refresh"
                aria-label="Refresh models"
                title="Refresh models"
                disabled={refreshing}
                onClick={async () => {
                  setRefreshing(true);
                  try {
                    await onRefresh();
                  } finally {
                    setRefreshing(false);
                    input.current?.focus();
                  }
                }}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    e.preventDefault();
                    close();
                  } else if (e.key === "Tab") {
                    if (e.shiftKey) {
                      e.preventDefault();
                      compareToggle.current?.focus();
                    } else if (toStrip()) e.preventDefault();
                  }
                }}
              >
                {refreshing ? <Spinner size={14} /> : <IconRefresh size={15} />}
              </button>
            </div>
            {currentModel || (shaped.hidden.length > 0 && !comparing) ? (
              <div className="model-now">
                {currentModel ? (
                  <div className="model-current">
                    <span>Current</span> <strong>{currentModel.name}</strong>
                  </div>
                ) : null}
                {shaped.hidden.length > 0 && !comparing ? (
                  <button
                    type="button"
                    className="model-hidden-toggle"
                    aria-expanded={showHidden}
                    onClick={() => {
                      setFilter("all");
                      setShowHidden((v) => !v);
                    }}
                  >
                    {showHidden ? <IconEyeOff size={13} /> : <IconEye size={13} />}
                    {showHidden ? "Leave out" : "Show"} {shaped.hidden.length} hidden {shaped.hidden.length === 1 ? "model" : "models"}
                  </button>
                ) : null}
              </div>
            ) : null}
            {listAction ? (
              <button
                type="button"
                className="model-list-action"
                onClick={() => {
                  listAction.onSelect();
                  close(false);
                }}
              >
                {listAction.label}
              </button>
            ) : null}
            {filters.length > 0 ? (
              <div className="model-filter-bar">
                <div
                  ref={strip}
                  className="model-filters"
                  role="group"
                  aria-label="Show models from"
                  onKeyDown={(e) => {
                    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
                    if (step !== 0) {
                      e.preventDefault();
                      pickFilter(filters[Math.min(filters.length - 1, Math.max(0, chosen + step))]!.id, true);
                    } else if (e.key === "Escape") {
                      e.preventDefault();
                      close();
                    } else if (e.key === "ArrowDown") {
                      e.preventDefault();
                      input.current?.focus();
                    } else if (e.key === "Tab") {
                      if (e.shiftKey) {
                        e.preventDefault();
                        refreshButton.current?.focus();
                      } else close(false);
                    }
                  }}
                >
                  <SlidingIndicator target={strip} active={chosen} of="button" className="model-filter-face" />
                  {filters.map((f, i) => (
                    <button key={f.id} type="button" className={`model-filter${i === chosen ? " is-on" : ""}`} aria-pressed={i === chosen} tabIndex={i === chosen ? 0 : -1} onClick={() => pickFilter(f.id)}>
                      {f.label} <span>{f.count}</span>
                    </button>
                  ))}
                </div>
                {/* For a mouse: the arrow keys already walk the strip, and a finger swipes it. The search keeps the keyboard. */}
                <div className={`model-filter-step is-back${more.back ? "" : " is-gone"}`} onMouseDown={(e) => e.preventDefault()}>
                  <button type="button" className="ghost-icon" aria-label="Earlier filters" title="Earlier filters" tabIndex={-1} onClick={() => more.page(-1)}><IconChevronLeft size={12} /></button>
                </div>
                <div className={`model-filter-step is-on${more.on ? "" : " is-gone"}`} onMouseDown={(e) => e.preventDefault()}>
                  <button type="button" className="ghost-icon" aria-label="More filters" title="More filters" tabIndex={-1} onClick={() => more.page(1)}><IconChevronRight size={12} /></button>
                </div>
              </div>
            ) : null}
            <Collapse open={charted} unfurl>
              <FrontierChart
                points={frontier}
                short={place.maxHeight < 480}
                active={rows[active]?.key ?? null}
                current={effectiveKey}
                onPoint={pointTo}
                onPick={(point) => {
                  const i = rowOf(point);
                  const model = compareFlat[i];
                  if (model) choose(model, document.getElementById(`${listId}-opt-${i}`));
                }}
              />
            </Collapse>
            <div className="model-list" id={listId} ref={list} role="listbox" aria-label="Models" style={held === null ? undefined : { ["--model-list-h" as string]: `${held}px` }}>
              <div ref={face} className="model-face" aria-hidden="true" hidden />
              {comparing
                ? compareFlat.map((model, i) => (
                    <ModelRow
                      key={`cmp:${model.key}`}
                      id={`${listId}-opt-${i}`}
                      index={i}
                      model={model}
                      kind="compare"
                      from={compareFrom[model.key]}
                      score={scored.get(model.key)}
                      query={query}
                      active={i === active}
                      current={model.key === current}
                      editable={prefsEditable}
                      acts={acts}
                    />
                  ))
                : sections.map((section) => (
                    <div key={section.provider} role="group" aria-label={section.label ?? providerLabel(section)} className={`model-group${section.kind === "hidden" ? " is-hidden" : ""}`}>
                      <div className="model-group-head" aria-hidden="true">
                        <span>{section.label ?? providerLabel(section)}</span>
                        <span>{section.models.length}</span>
                      </div>
                      {section.models.map((model) => {
                        index += 1;
                        return (
                          <ModelRow
                            key={`${section.provider}:${model.key}`}
                            id={`${listId}-opt-${index}`}
                            index={index}
                            model={model}
                            kind={section.kind}
                            from={section.from?.[model.key]}
                            query={query}
                            active={index === active}
                            current={model.key === current}
                            editable={prefsEditable}
                            acts={acts}
                          />
                        );
                      })}
                    </div>
                  ))}
              {rows.length === 0 ? (
                <div className="model-empty">
                  <p>{query.trim() ? `No models match “${query}”` : "No models"}{filterId === "all" ? "" : ` in ${filters[chosen]!.label}`}</p>
                  {filterId === "all" ? null : (
                    <button
                      type="button"
                      className="btn"
                      onClick={() => {
                        pickFilter("all");
                        input.current?.focus();
                      }}
                    >
                      Search all models
                    </button>
                  )}
                </div>
              ) : null}
            </div>
            {rows[active] ? <ModelFoot model={rows[active]} /> : null}
            {prefsError ? (
              <div className="model-note" role="alert">
                {prefsError}
              </div>
            ) : null}
            {footerLevels.length > 0 && onThinking ? (
              // The level a new chat starts on, as the effort slider (its first stop is the model's own default). A model
              // with other levels is a new slider: its stops are different stops.
              <div className="model-thinking" role="group" aria-label="Thinking level">
                <EffortSlider key={footerLevels.join("|")} levels={["", ...footerLevels]} current={thinking ?? ""} closing={leaving} autoFocus={false} titleOf={startLevelTitle} onSelect={onThinking} />
              </div>
            ) : null}
            </div>
          </div>
          </>
        );
        return viewportSheet && sheetHost ? createPortal(sheet, sheetHost) : sheet;
      })() : null}
    </div>
  );
}
