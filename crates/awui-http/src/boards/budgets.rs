//! Board spend folding and caps, the Rust side of the golden `src/server/boards/budgets.ts`:
//! `None` is "nothing priced yet", never zero, so an unpriced run neither invents a total nor
//! erases dollars an earlier or later priced run reported. One `Spend` serves a bot's daily
//! window and a room's live total, so both caps read the same rule.
use serde_json::Value;

/// What one bot's (or one room's) runs added up to: priced dollars and invocations.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Spend {
    pub cost: Option<f64>,
    pub runs: usize,
}

impl Spend {
    /// One run always counts as an invocation; its usage adds dollars only when the harness
    /// priced it. A missing, null, or non-numeric cost adds nothing: unpriced is not zero.
    pub(crate) fn add_run(&mut self, usage: &Value) {
        self.runs += 1;
        if let Some(cost) = usage.get("cost").and_then(Value::as_f64) {
            self.cost = Some(self.cost.unwrap_or(0.0) + cost);
        }
    }

    /// The invocation cap stops priced and unpriced work alike.
    pub(crate) fn invocations_reached(&self, max: usize) -> bool {
        self.runs >= max
    }

    /// The dollar cap stops only priced spend: nothing priced (`None`) never trips it, while
    /// a priced total at or above the cap does, including a priced zero under a cap of zero.
    pub(crate) fn cost_reached(&self, max: f64) -> bool {
        self.cost.is_some_and(|cost| cost >= max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unpriced_runs_count_and_never_erase_or_invent_dollars() {
        let mut spend = Spend::default();
        spend.add_run(&json!({"cost": null, "steps": 1}));
        assert_eq!(spend, Spend { cost: None, runs: 1 });
        assert!(!spend.cost_reached(0.0), "nothing priced never trips a dollar cap, even zero");
        assert!(spend.invocations_reached(1), "an unpriced run still counts as an invocation");

        spend.add_run(&json!({"cost": 0.04}));
        spend.add_run(&json!({"steps": 1}));
        assert_eq!(spend, Spend { cost: Some(0.04), runs: 3 }, "an unpriced run after a priced one must not erase it");
        assert!(spend.cost_reached(0.04));
        assert!(!spend.cost_reached(0.05));

        spend.add_run(&json!({"cost": 0.0}));
        assert_eq!(spend.cost, Some(0.04));
        let mut zero = Spend::default();
        zero.add_run(&json!({"cost": 0.0}));
        assert!(zero.cost_reached(0.0), "a priced zero is a known amount, not unpriced");
    }
}
