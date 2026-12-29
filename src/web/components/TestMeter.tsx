// A running command's progress (tests, or a build's crates, derivations or steps)
// as a bar: how many of how many, the failures as their own red stretch at the
// end of the fill, and what runs now. Drawn under a running command's row and in
// a background job's card, from testProgress (shared/output-facts.ts). A tool
// that never says its total gets the count alone: a bar would be a guess.
import type { CSSProperties } from "react";
import { progressRest, type TestProgress } from "../../shared/output-facts.js";

export function TestMeter({ progress, live = true }: { progress: TestProgress; live?: boolean }) {
  const { done, total, failed, current } = progress;
  const share = total > 0 ? done / total : 0;
  const failShare = total > 0 ? Math.min(failed, done) / total : 0;
  const unit = progress.unit ?? "tests";
  const text = `${unit === "%" ? `${done}%` : `${done} of ${total} ${unit}`}${failed > 0 ? `, ${failed} failed` : ""}`;
  return (
    <div className={`test-meter${live ? " is-live" : ""}${failed > 0 ? " has-failed" : ""}`} data-testid="test-meter">
      <div className="test-meter-top">
        <span className="test-meter-count">
          <strong>{done}</strong>
          {progressRest(progress)}
        </span>
        {failed > 0 ? <span className="test-meter-failed"><span className="test-dot failed" aria-hidden="true" />{failed} failed</span> : null}
      </div>
      {total > 0 ? (
        <div
          className="test-meter-track"
          role="progressbar"
          aria-label={unit === "%" ? "Progress" : `${unit[0]?.toUpperCase()}${unit.slice(1)}`}
          aria-valuemin={0}
          aria-valuemax={total}
          aria-valuenow={done}
          aria-valuetext={text}
          style={{ "--done": share, "--failed": failShare } as CSSProperties}
        >
          <span className="test-meter-fill fluid-fill"><span className="fill-sheen" aria-hidden="true" /></span>
          <span className="test-meter-fail" />
        </div>
      ) : null}
      {current ? (
        <div className="test-meter-now" title={current}>
          {current}
        </div>
      ) : null}
    </div>
  );
}
