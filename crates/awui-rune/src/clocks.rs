//! Millisecond clocks for labels must not inherit a streaming frame's cadence.
//! They update on whole-period boundaries and disappear when no label ticks.

/// Seconds until the next 1 Hz boundary, with a nonzero duration at the boundary.
pub(crate) fn next_second_after(wall_ms: f64) -> std::time::Duration {
    let remainder = (wall_ms / 1000.0).rem_euclid(1.0);
    std::time::Duration::from_secs_f64(if remainder == 0.0 { 1.0 } else { 1.0 - remainder })
}

#[cfg(test)]
mod tests {
    #[test]
    fn labels_wait_for_a_second_boundary_instead_of_mount_time() {
        assert!((super::next_second_after(1_240.0).as_secs_f64() - 0.760).abs() < 0.0001);
        assert_eq!(super::next_second_after(2_000.0).as_secs_f64(), 1.0);
        assert!((super::next_second_after(-1.0).as_secs_f64() - 0.001).abs() < 0.0001);
    }
}
