//! The terminal's wire limits that both sides must agree on (`src/shared/terminal-limits.ts`). This is
//! separate from the larger protocol schema so a terminal frame can share one number without that schema.

/// The most characters one write to a terminal may carry (the write route's schema); a larger paste goes in pieces.
pub const TERMINAL_WRITE_MAX: usize = 16_384;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_the_terminal_wire_limit() { assert_eq!(TERMINAL_WRITE_MAX, 16_384); }
}
