//! Time-ratio helpers for tests that pin a complexity rule between sizes `n` and `4n`.

use std::time::{Duration, Instant};

/// Largest accepted `t(4n) / t(n)` for a kernel that is linear in `n`.
///
/// A linear step from `n` to `4n` multiplies the time by 4 and a quadratic one by 16; 8 is their
/// geometric mean, so it leaves room for noise on the linear side and still fails a quadratic one.
pub const LINEAR_GROWTH_MAX_RATIO: f64 = 8.0;

/// The smallest of `repetitions` wall-clock times of `f`.
///
/// The minimum carries less scheduler noise than the mean when other tests run in parallel.
///
/// # Panics
///
/// Panics when `repetitions` is zero.
pub fn min_elapsed(repetitions: usize, mut f: impl FnMut()) -> Duration {
    assert!(repetitions > 0, "min_elapsed: repetitions must be > 0");
    (0..repetitions).fold(Duration::MAX, |best, _| {
        let start = Instant::now();
        f();
        best.min(start.elapsed())
    })
}

/// Asserts that `t(4n) / t(n)` is at most [`LINEAR_GROWTH_MAX_RATIO`].
///
/// # Panics
///
/// Panics, naming `kernel`, the ratio and both times, when the ratio is above the bound.
pub fn assert_linear_growth(kernel: &str, at_n: Duration, at_4n: Duration) {
    let ratio = at_4n.as_secs_f64() / at_n.as_secs_f64();
    assert!(
        ratio <= LINEAR_GROWTH_MAX_RATIO,
        "{kernel}: t(4n)/t(n) = {ratio:.2} ({at_4n:?} / {at_n:?}) is above {LINEAR_GROWTH_MAX_RATIO}"
    );
}
