// The model picker's rows and the strip under them. A row is columns, not a run of text: the family's mark, the name,
// the strongest reasoning level, whether it reads images. The check, or a favorite's star, follows the name, and the
// row's own controls take the last two columns while it is pointed at, so no column is kept empty for them. So the same fact is at the same place all the way down the list; the id and the full level list are said once,
// for the row under the highlight, in the strip at the foot.
//
// A row is memoised: a catalogue has 150 of them, and moving the highlight must redraw two.
import { memo, type CSSProperties, type RefObject } from "react";
import type { ModelInfo } from "../../shared/protocol.js";
import { levelTitle } from "../config-summary.js";
import { IconCheck, IconEye, IconEyeOff, IconGauge, IconImage, IconStar, IconX } from "../icons.js";
import { capabilityLines } from "../model-capabilities.js";
import { levelWord, modelMark, nameParts } from "../model-rows.js";
import { HarnessMark } from "./HarnessMark.js";

/** What a row can ask for; held in a ref by the picker so a row's props stay the same between renders. */
export interface RowActs {
  hover: (index: number) => void;
  choose: (model: ModelInfo, row: HTMLElement) => void;
  favorite: (model: ModelInfo) => void;
  hide: (model: ModelInfo) => void;
}

/** A model family's mark: the maker's own where awui ships it, else its initial, on a faint tile of its hue. */
export function ModelMark({ name }: { name: string }) {
  const mark = modelMark(name);
  return (
    <span className="model-mark" aria-hidden="true" style={{ "--mark": `var(--${mark.hue})` } as CSSProperties}>
      {mark.art ? <HarnessMark harness={mark.art} size={15} /> : mark.letter}
    </span>
  );
}

export const ModelRow = memo(function ModelRow({
  id,
  index,
  model,
  kind,
  from,
  score,
  query,
  active,
  current,
  editable,
  acts,
}: {
  id: string;
  index: number;
  model: ModelInfo;
  /** A row of the hidden group, the row that adds a typed model, or a compare row (its facts under its name). */
  kind?: "hidden" | "add" | "compare";
  /** What tells it from another of the same name: its provider, or its id. */
  from?: string;
  /** A compare row's score and list price, when the catalogue has them. */
  score?: string;
  query: string;
  active: boolean;
  current: boolean;
  /** Whether the star and Hide can be saved here. */
  editable: boolean;
  acts: RefObject<RowActs>;
}) {
  const stop = (e: React.MouseEvent | React.PointerEvent) => e.stopPropagation();
  const word = levelWord(model);
  const hidden = kind === "hidden";
  return (
    <div
      id={id}
      role="option"
      data-model={model.key}
      aria-selected={current}
      aria-label={kind === "compare" ? model.name : undefined}
      className={`model-option${kind ? ` is-${kind}` : ""}${active ? " is-active" : ""}${current ? " is-current" : ""}`}
      onPointerMove={() => acts.current.hover(index)}
      onClick={(e) => acts.current.choose(model, e.currentTarget)}
    >
      <ModelMark name={model.name} />
      <span className="model-title">
        <span className="model-name">
          {nameParts(model.name, query).map((part, i) => (part.hit ? <span key={i} className="model-hit">{part.text}</span> : part.text))}
        </span>
        {from ? <span className="model-from">{from}</span> : null}
        {kind === "compare" ? (
          <span className="model-caps">
            {capabilityLines(model).map((line) => (
              <span key={line} className="model-cap">
                {line}
              </span>
            ))}
            {score ? <span className="model-cap">{score}</span> : null}
          </span>
        ) : current ? (
          <span className="model-check">
            <IconCheck size={14} />
          </span>
        ) : model.favorite && !hidden ? (
          <span className="model-starred" aria-hidden="true">
            <IconStar size={12} />
          </span>
        ) : null}
      </span>
      {kind === "add" ? (
        <span className="model-tag">Not listed by the harness: it is sent as typed</span>
      ) : kind === "compare" ? null : (
        <>
          {word ? (
            // The ceiling, not the level in force (that one is on the chip that opened this list), so it is said in full
            // to a screen reader and on hover: a bare "High" read as a contradiction of the chat's own level.
            <span className="model-tag" title={`Reasoning levels: ${model.levels!.map(levelTitle).join(", ")}`}>
              <span className="visually-hidden">Reasoning up to {levelTitle(model.levels![model.levels!.length - 1]!)}</span>
              <span aria-hidden="true" data-word={word} />
            </span>
          ) : null}
          {model.vision ? (
            <span className="model-sees" title="Reads images" aria-hidden="true">
              <IconImage size={14} />
            </span>
          ) : null}
        </>
      )}
      {editable && kind !== "add" ? (
        <span className="model-row-actions">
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
                acts.current.favorite(model);
              }}
            >
              <IconStar size={13} />
            </button>
          )}
          {kind === "compare" ? null : (
            <button
              type="button"
              tabIndex={-1}
              className="model-fav model-hide"
              aria-label={model.custom ? `Remove ${model.name}` : hidden ? `Show ${model.name}` : `Hide ${model.name}`}
              title={model.custom ? "Remove this model you added" : hidden ? "Show it in every model menu again" : "Hide it from every model menu (the one in use always shows)"}
              onPointerDown={stop}
              onClick={(e) => {
                stop(e);
                acts.current.hide(model);
              }}
            >
              {model.custom ? <IconX size={13} /> : hidden ? <IconEye size={13} /> : <IconEyeOff size={13} />}
            </button>
          )}
        </span>
      ) : null}
      {kind === "compare" ? <span className="model-check">{current ? <IconCheck size={14} /> : null}</span> : null}
    </div>
  );
});

/** The strip under the list: the highlighted model's whole key, and what its harness declared about it. It picks nothing. */
export function ModelFoot({ model }: { model: ModelInfo }) {
  const levels = model.levels?.map(levelTitle) ?? [];
  const range = levels.length > 1 ? `${levels[0]} to ${levels[levels.length - 1]}` : (levels[0] ?? (model.reasoning ? "Reasoning" : ""));
  return (
    <div className="model-foot">
      <div className="model-foot-words" key={model.key}>
        <span className="model-foot-key">{model.key}</span>
        {range ? (
          <span className="model-foot-fact" title={levels.length > 0 ? `Reasoning levels: ${levels.join(", ")}` : undefined}>
            <IconGauge size={13} />
            {range}
          </span>
        ) : null}
        {model.vision ? (
          <span className="model-foot-fact">
            <IconImage size={13} />
            Reads images
          </span>
        ) : null}
      </div>
    </div>
  );
}
