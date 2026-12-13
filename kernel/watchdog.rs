// SPDX-License-Identifier: (GPL-2.0-only OR MIT)
//! Monitor host backpressure and an isolated transmission pending in SM2.
//! This is a host deadline, unrelated to CAN error counters or ACK.
#[derive(Default)]
pub(crate) struct Watchdog(Option<i64>);

impl Watchdog {
    pub(crate) fn expired(&mut self, blocked: bool, clock: impl FnOnce() -> i64) -> bool {
        self.elapsed(blocked, clock, 1_000_000_000)
    }

    fn elapsed(&mut self, blocked: bool, clock: impl FnOnce() -> i64, ns: i64) -> bool {
        if !blocked {
            self.0 = None;
            return false;
        }
        let now = clock();
        now.saturating_sub(*self.0.get_or_insert(now)) >= ns
    }
}

/// Only follow the observed 0 -> 1 transition on a single write.
/// Further writes or a different queue depth invalidate attribution.
pub(crate) struct SingleTx {
    deadline_ns: i64,
    previous: u16,
    armed: bool,
    total: Watchdog,
    quiet: Watchdog,
}

impl SingleTx {
    pub(crate) fn new(ms: u32) -> Self {
        Self {
            deadline_ns: i64::from(ms) * 1_000_000,
            previous: 0,
            armed: false,
            total: Watchdog::default(),
            quiet: Watchdog::default(),
        }
    }

    pub(crate) fn timeout(
        &mut self,
        sent: usize,
        pending: u16,
        received: bool,
        clock: impl FnOnce() -> i64,
    ) -> bool {
        if sent != 0 || pending != 1 {
            self.armed = sent == 1 && self.previous == 0 && pending == 1;
        }
        self.previous = pending;
        if !self.armed {
            self.total = Watchdog::default();
            self.quiet = Watchdog::default();
            return false;
        }
        let now = clock();
        // Valid RX may be winning arbitration over our single pending TX.
        // Defer short warnings but keep the absolute one-second bound.
        if received {
            self.quiet = Watchdog::default();
        }
        let expired =
            self.total.expired(true, || now) || self.quiet.elapsed(true, || now, self.deadline_ns);
        if expired {
            self.armed = false;
        }
        expired
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_continuous_stall_expires() {
        let mut timer = Watchdog::default();
        assert!(!timer.expired(false, || panic!()));
        assert!(!timer.expired(true, || 10));
        assert!(!timer.expired(true, || 1_000_000_009));
        assert!(timer.expired(true, || 1_000_000_010));
        assert!(!timer.expired(false, || panic!()));
        assert!(!timer.expired(true, || 9_000_000_000));
    }

    #[test]
    fn short_ack_gap_recovers_without_timeout() {
        let mut tx = SingleTx::new(1000);
        assert!(!tx.timeout(1, 0, false, || 0));
        assert!(!tx.timeout(1, 1, false, || 10));
        for poll in 1..73 {
            assert!(!tx.timeout(0, 1, false, || poll * 1_350_000));
        }
        assert!(!tx.timeout(0, 0, false, || 100_000_000));
        assert!(!tx.timeout(1, 0, false, || 2_000_000_000));
    }

    #[test]
    fn single_tx_timeout_is_once_until_drained() {
        let mut tx = SingleTx::new(1000);
        for start in [0, 5_000_000_000] {
            assert!(!tx.timeout(1, 1, false, || start));
            assert!(!tx.timeout(0, 1, false, || start + 999_999_999));
            assert!(tx.timeout(0, 1, false, || start + 1_000_000_000));
            assert!(!tx.timeout(0, 1, false, || start + 3_000_000_000));
            assert!(!tx.timeout(0, 0, false, || start + 4_000_000_000));
        }
    }

    #[test]
    fn short_deadlines_only_report_once_and_cancel_on_drain() {
        for ms in [10, 20] {
            let ns = i64::from(ms) * 1_000_000;
            let mut tx = SingleTx::new(ms);
            assert!(!tx.timeout(1, 1, false, || 0));
            assert!(!tx.timeout(0, 1, false, || ns - 1));
            assert!(tx.timeout(0, 1, false, || ns));
            assert!(!tx.timeout(0, 1, false, || 2 * ns));
            assert!(!tx.timeout(0, 0, false, || 3 * ns));
            assert!(!tx.timeout(1, 1, false, || 4 * ns));
            assert!(!tx.timeout(0, 0, false, || 6 * ns));
            assert!(!tx.timeout(1, 1, false, || 7 * ns));
            assert!(!tx.timeout(1, 1, false, || 8 * ns));
            assert!(!tx.timeout(0, 1, false, || 9 * ns));
        }
    }

    #[test]
    fn rx_defers_short_warning_until_quiet_or_drained() {
        for ms in [10, 20] {
            let ns = i64::from(ms) * 1_000_000;
            let mut tx = SingleTx::new(ms);
            assert!(!tx.timeout(1, 1, false, || 0));
            for i in 1..=40 {
                assert!(!tx.timeout(0, 1, true, || i * 1_000_000));
            }
            assert!(!tx.timeout(0, 0, false, || 41_000_000));
            assert!(!tx.timeout(1, 1, true, || 50_000_000));
            assert!(!tx.timeout(0, 1, true, || 60_000_000));
            assert!(!tx.timeout(0, 1, false, || 60_000_000 + ns - 1));
            assert!(tx.timeout(0, 1, false, || 60_000_000 + ns));
            assert!(!tx.timeout(0, 1, false, || 2_000_000_000));
        }
    }

    #[test]
    fn rx_cannot_hide_a_stuck_tx_indefinitely() {
        let mut tx = SingleTx::new(10);
        assert!(!tx.timeout(1, 1, true, || 0));
        assert!(!tx.timeout(0, 1, true, || 999_999_999));
        assert!(tx.timeout(0, 1, true, || 1_000_000_000));
        assert!(!tx.timeout(0, 1, true, || 2_000_000_000));
    }

    #[test]
    fn ambiguous_backlogs_do_not_imply_a_single_stalled_frame() {
        for sequence in [vec![18], vec![0], vec![1, 1]] {
            let mut tx = SingleTx::new(1000);
            for n in sequence {
                assert!(!tx.timeout(n, 1, false, || 0));
            }
            assert!(!tx.timeout(0, 1, false, || 2_000_000_000));
        }
    }
}
