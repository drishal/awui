// Searchable model picker anchored to the composer's model pill (DeepSeek
// Harness's composer seat), with Hermes's "Current" line and OpenCode-style
// matching plus recents. Combobox + listbox semantics; on phones it opens as
// a bottom sheet.
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type RefObject, type ReactNode } from "react";
import { createPortal } from "react-dom";
import type { ModelInfo } from "../../shared/protocol.js";
import { useDismiss, useLeave } from "../hooks.js";
import { IconCheck, IconChevronDown, IconEye, IconEyeOff, IconRefresh, IconSearch, IconX, Spinner } from "../icons.js";
import { levelTitle } from "../config-summary.js";

import { groupModels, compareModels, type ModelGroup } from "../model-search.js";
import { capabilityLines } from "../model-capabilities.js";
import { addCustomModel, applyModelPrefs, customModelInfo, isModelKey, removeCustomModel, toggleFavoriteModel, toggleHiddenModel } from "../../shared/model-prefs.js";
import { saveModelPrefs, useModelPrefs, useModelPrefsEditable } from "../model-prefs.js";
import { usePopupMorph } from "../model-morph.js";
import { load, save } from "../storage.js";
import { Dot } from "./Dot.js";
import { EffortSlider } from "./EffortSlider.js";
import { harnessColor } from "../harness-colors.js";
import { IconSpark } from "../icons.js";
import { rememberChoice, useChoiceLanding } from "../choice-morph.js";

/** A start-level stop's words: no level at all is the model's own default. */
const startLevelTitle = (level: string): string => (level === "" ? "Model default" : levelTitle(level));

const MAX_RECENT = 5;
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
  const sections = useMemo<Array<ModelGroup & { recent?: boolean; label?: string; hidden?: boolean }>>(() => {
    if (!showPop) return [];
    const add = addKey ? [{ provider: "Add", label: "Add a model", models: [customModelInfo({ key: addKey })] }] : [];
    const hidden = showHidden && shaped.hidden.length > 0 ? groupModels(shaped.hidden, query, null).flatMap((g) => g.models) : [];
    const hiddenSection = hidden.length > 0 ? [{ provider: "Hidden", models: hidden, hidden: true }] : [];
    const groups = groupModels(allModels, query, current);
    if (query.trim()) return [...add, ...groups, ...hiddenSection];
    const favored = allModels.filter((m) => m.favorite);
    const recent = load<string[]>(recentKey, [])
      .filter((k) => k !== current && !favorites.includes(k))
      .map((k) => allModels.find((m) => m.key === k))
      .filter((m): m is ModelInfo => m !== undefined)
      .slice(0, MAX_RECENT);
    return [
      ...(favored.length > 0 ? [{ provider: "Favorites", models: favored, recent: true }] : []),
      ...(recent.length > 0 ? [{ provider: "Recent", models: recent, recent: true }] : []),
      ...groups,
      ...hiddenSection,
    ];
  }, [showPop, allModels, shaped.hidden, showHidden, query, current, recentKey, favorites, addKey]);
  const flat = useMemo(() => sections.flatMap((s) => s.models), [sections]);

  // The compare list: the same catalogue, favorites first, filtered by the same
  // search. The favourite button stays usable when nothing matches.
  const compareFlat = useMemo(
    () => (comparing ? compareModels(allModels, query, favorites) : []),
    [comparing, allModels, query, favorites],
  );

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
    const above = (card?.top ?? rect.top) - band.top - 8;
    const below = band.bottom - rect.bottom - 16;
    // Side selection is from the chip, just like its CSS anchor. In the composer there is
    // deliberately no room below the card, so the model opens upward beside its own chip.
    const useBelow = !composer && above < 280 && below > above;
    const room = useBelow ? below : above;
    // Inside a dialog the measured placement (model-morph) owns the height: it knows the sheet's head and the pane a
    // Settings section scrolls in, and it sets the panel's own max-height. A second guess here would only fight it,
    // so the stylesheet's plain cap stays until that measurement lands.
    const measured = trigger.current.closest(".dialog-body") !== null;
    setPlace({ below: useBelow, maxHeight: measured ? 520 : Math.max(120, Math.min(520, room)) });
    const start = flat.findIndex((m) => m.key === current);
    // Typed ahead, the first match is the one Enter takes; opened plain, the current model is.
    setActive(start >= 0 && !query ? start : 0);
    // Focusing the search must not scroll the pane under the menu: a Settings section would jump to reveal a field
    // the placement is about to move anyway.
    input.current?.focus({ preventScroll: true });
    input.current?.setSelectionRange(query.length, query.length);
    // Runs only when the picker opens.
  }, [open]);

  const pop = useRef<HTMLDivElement>(null);
  // A phone sheet is portaled out of the trigger. Count it as inside, or its own
  // pointer-down closes the sheet before the tap can choose a model (as AgentPicker does).
  const reach = useMemo<RefObject<HTMLElement | null>>(() => ({ get current() { return { contains: (node: Node | null) => !!(wrap.current?.contains(node) || pop.current?.contains(node)) } as HTMLElement; } }), []);
  // Every composer picker contracts to its actual trigger; measurements are taken in the panel's
  // own local space, regardless of whether its containing block is a card, a phone sheet or a page.
  usePopupMorph(trigger, pop, showPop, leaving, true);

  useEffect(() => {
    if (!open) return;
    document.getElementById(`${listId}-opt-${active}`)?.scrollIntoView({ block: "nearest" });
  }, [open, active, listId]);

  // Pointerdown outside dismisses without stealing its target's focus. Escape belongs to the
  // search/refresh keys below: they close once and restore the exact invoking chip.
  useDismiss(reach, open, () => close(false), { escape: true, escapeFocus: () => trigger.current?.focus() });

  const onKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    const rows = comparing ? compareFlat : flat;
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
        const body = (
          <>
            <div className={`model-backdrop${leaving ? " is-leaving" : ""}`} aria-hidden="true" onClick={() => close(false)} />
            <div
              ref={pop}
              className={`model-pop${place.below ? " is-below" : ""}${leaving ? " is-leaving" : ""}`}
              role="dialog"
              aria-label="Choose a model"
              style={{ ["--pop-max-h" as string]: `${place.maxHeight}px` }}
            >
            {header}
            <div className="model-search">
              <IconSearch size={14} />
              <input
                ref={input}
                role="combobox"
                aria-expanded="true"
                aria-controls={listId}
                aria-autocomplete="list"
                aria-activedescendant={flat.length > 0 ? `${listId}-opt-${active}` : undefined}
                aria-label="Search models"
                placeholder="Search models"
                autoComplete="off"
                spellCheck={false}
                value={query}
                onChange={(e) => {
                  setQuery(e.target.value);
                  setActive(0);
                }}
                onKeyDown={onKeyDown}
              />
              <span className="model-count" aria-live="polite">
                {(comparing ? compareFlat : flat).length} {(comparing ? compareFlat : flat).length === 1 ? "model" : "models"}
              </span>
              <button
                ref={compareToggle}
                type="button"
                className={`model-compare-toggle${comparing ? " is-on" : ""}`}
                aria-pressed={comparing}
                aria-label="Compare models"
                title="Compare models"
                onClick={() => {
                  setComparing((c) => !c);
                  setActive(0);
                }}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    e.preventDefault();
                    close();
                  } else if (e.key === "Tab") {
                    // Shift+Tab back to the search; Tab on to the refresh button, whose
                    // own Tab handler closes the picker past it.
                    if (e.shiftKey) {
                      e.preventDefault();
                      input.current?.focus();
                    } else if (refreshButton.current && !refreshButton.current.disabled) {
                      e.preventDefault();
                      refreshButton.current.focus();
                    } else close(false);
                  }
                }}
              >
                <IconSpark size={12} />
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
                      input.current?.focus();
                    } else close(false);
                  }
                }}
              >
                {refreshing ? <Spinner size={13} /> : <IconRefresh size={14} />}
              </button>
            </div>
            {currentModel ? (
              <div className="model-current">
                Current <strong>{currentModel.name}</strong>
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
            <div className="model-list" id={listId} role="listbox" aria-label="Models">
              {comparing ? (
                <>
                  {compareFlat.map((model) => {
                    index += 1;
                    const i = index;
                    const fav = favorites.includes(model.key);
                    return (
                      <div
                        key={`cmp:${model.key}`}
                        id={`${listId}-opt-${i}`}
                        role="option"
                        aria-selected={model.key === current}
                        aria-label={model.name}
                        className={`model-option is-compare${i === active ? " is-active" : ""}${model.key === current ? " is-current" : ""}`}
                        onPointerMove={() => setActive(i)}
                        onClick={() => choose(model)}
                      >
                        <span className="model-name">{model.name}</span>
                        <span className="model-caps">
                          {capabilityLines(model).map((line) => (
                            <span key={line} className="model-cap">
                              {line}
                            </span>
                          ))}
                        </span>
                        {prefsEditable ? (
                          <button
                            type="button"
                            className={`model-fav${fav ? " is-fav" : ""}`}
                            aria-pressed={fav}
                            aria-label={fav ? `Unfavorite ${model.name}` : `Favorite ${model.name}`}
                            title={fav ? `Unfavorite ${model.name}` : `Favorite ${model.name}`}
                            onClick={(e) => {
                              e.stopPropagation();
                              savePrefs(toggleFavoriteModel(prefs, model.key));
                            }}
                          >
                            <IconSpark size={13} />
                          </button>
                        ) : null}
                      </div>
                    );
                  })}
                  {compareFlat.length === 0 ? <div className="model-empty">No models match “{query}”</div> : null}
                </>
              ) : (
                sections.map((section) => (
                <div key={section.provider} role="group" aria-label={section.label ?? providerLabel(section)} className={`model-group${section.hidden ? " is-hidden" : ""}`}>
                  <div className="model-group-head" aria-hidden="true">
                    <span>{section.label ?? providerLabel(section)}</span>
                    <span>{section.models.length}</span>
                  </div>
                  {section.models.map((model) => {
                    index += 1;
                    const i = index;
                    return (
                      <div
                        key={`${section.provider}:${model.key}`}
                        id={`${listId}-opt-${i}`}
                        role="option"
                        aria-selected={model.key === current}
                        className={`model-option${i === active ? " is-active" : ""}${model.key === current ? " is-current" : ""}`}
                        onPointerMove={() => setActive(i)}
                        onClick={(event) => choose(model, event.currentTarget)}
                      >
                        <span className="model-name">{model.name}</span>
                        {model.name.toLowerCase().replaceAll(" ", "-") !== model.id && providerLabel(section).toLowerCase() !== model.id.toLowerCase() ? <span className="model-id">{section.recent ? model.key : model.id}</span> : null}
                        {model.levels?.length ? (
                          // The strongest level; the harness lists them weakest first.
                          // The strongest level the model takes, said as the ceiling it is: the chat's own level is
                          // on the chip that opened this list, and a bare "high" beside it read as a contradiction.
                          <span className="model-tag" title={`Reasoning levels: ${model.levels.join(", ")}`}>
                            Reasoning up to {levelTitle(model.levels[model.levels.length - 1]!)}
                          </span>
                        ) : null}
                        {model.key === addKey ? (
                          <span className="model-tag">Not listed by the harness: it is sent as typed</span>
                        ) : !prefsEditable ? null : (
                          <ModelRowActions
                            model={model}
                            hidden={section.hidden === true}
                            onFavorite={() => savePrefs(toggleFavoriteModel(prefs, model.key))}
                            onHide={() => savePrefs(model.custom ? removeCustomModel(prefs, model.key) : toggleHiddenModel(prefs, model.key))}
                          />
                        )}
                        <span className="model-check">{model.key === current ? <IconCheck size={13} /> : null}</span>
                      </div>
                    );
                  })}
                </div>
              ))
              )}
              {!comparing && flat.length === 0 ? <div className="model-empty">No models match “{query}”</div> : null}
            </div>
            {shaped.hidden.length > 0 && !comparing ? (
              <button type="button" className="model-hidden-toggle" aria-expanded={showHidden} onClick={() => setShowHidden((v) => !v)}>
                {showHidden ? <IconEyeOff size={13} /> : <IconEye size={13} />}
                {showHidden ? "Leave out" : "Show"} {shaped.hidden.length} hidden {shaped.hidden.length === 1 ? "model" : "models"}
              </button>
            ) : null}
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
          </>
        );
        return viewportSheet && sheetHost ? createPortal(body, sheetHost) : body;
      })() : null}
    </div>
  );
}

/**
 * A row's own controls: the star (first in every model menu, on every device) and Hide (a custom model's Remove, a
 * hidden one's Show). They act on the prefs and never pick the row; a pointer press on them does not either.
 */
function ModelRowActions({ model, hidden, onFavorite, onHide }: { model: ModelInfo; hidden: boolean; onFavorite: () => void; onHide: () => void }) {
  const stop = (e: React.MouseEvent | React.PointerEvent) => e.stopPropagation();
  return (
    <span className={`model-row-actions${model.favorite ? " has-fav" : ""}`}>
      {hidden ? null : (
        <button
          type="button"
          tabIndex={-1}
          className={`model-fav${model.favorite ? " is-fav" : ""}`}
          aria-pressed={model.favorite === true}
          aria-label={model.favorite ? `Unfavorite ${model.name}` : `Favorite ${model.name}`}
          title={model.favorite ? "Unfavorite: no longer first in every model menu" : "Favorite: first in every model menu, on every device"}
          onPointerDown={stop}
          onClick={(e) => {
            stop(e);
            onFavorite();
          }}
        >
          <IconSpark size={13} />
        </button>
      )}
      <button
        type="button"
        tabIndex={-1}
        className="model-fav model-hide"
        aria-label={model.custom ? `Remove ${model.name}` : hidden ? `Show ${model.name}` : `Hide ${model.name}`}
        title={model.custom ? "Remove this model you added" : hidden ? "Show it in every model menu again" : "Hide it from every model menu (the one in use always shows)"}
        onPointerDown={stop}
        onClick={(e) => {
          stop(e);
          onHide();
        }}
      >
        {model.custom ? <IconX size={13} /> : hidden ? <IconEye size={13} /> : <IconEyeOff size={13} />}
      </button>
    </span>
  );
}
