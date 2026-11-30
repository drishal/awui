// A plan the agent handed over for review (T3 Code's proposed-plan card):
// Claude Code's ExitPlanMode or pi-plan-mode's plan_mode_complete, drawn as
// Markdown instead of a tool row's JSON. On the latest turn, with the agent idle
// and nothing asked of you, Implement sends IMPLEMENT_TEXT and Revise starts a
// message about it; while the harness itself asks (Claude's plan approval,
// pi-plan-mode's review menu), its question above the composer is the way to
// answer instead.
import { addToDraft } from "../draft-bus.js";
import { IconPlan } from "../icons.js";
import { Markdown } from "./Markdown.js";

export const IMPLEMENT_TEXT = "Implement the plan.";

export function PlanCard({ plan, onImplement }: { plan: string; onImplement: (() => void) | null }) {
  return (
    <section className="plan-card" aria-label="Proposed plan" data-testid="plan-card">
      <header className="plan-card-head">
        <IconPlan size={14} />
        <span>Plan</span>
      </header>
      <div className="plan-card-body">
        <Markdown text={plan} />
      </div>
      {onImplement ? (
        <footer className="plan-card-foot">
          <span className="plan-card-actions">
            <button type="button" className="btn btn-small" onClick={() => addToDraft("About the plan: ")}>
              Revise
            </button>
            <button type="button" className="btn btn-small btn-primary" onClick={onImplement}>
              Implement
            </button>
          </span>
        </footer>
      ) : null}
    </section>
  );
}
