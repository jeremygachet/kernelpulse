#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyzer::{AnomalyKind, Severity};
    use crate::model::ProcEventKind;
    use proptest::prelude::*;

    fn sys(ts: f64) -> PendingRow {
        PendingRow::System(SystemStats {
            ts,
            ..Default::default()
        })
    }

    fn prow(pid: u32) -> ProcessRow {
        ProcessRow {
            pid,
            name: format!("proc{pid}"),
            cpu: 1.0,
            mem: 1000,
            read_bps: 0.0,
            write_bps: 0.0,
        }
    }

    fn procs(ts: f64, n: u32) -> PendingRow {
        PendingRow::Processes {
            ts,
            rows: (0..n).map(prow).collect(),
        }
    }

    fn event(ts: f64, cmd: &str) -> PendingRow {
        PendingRow::Event(ProcEvent {
            ts,
            pid: 1,
            name: "p".into(),
            kind: ProcEventKind::Started,
            lifetime: 0.0,
            cmd: cmd.into(),
        })
    }

    fn anomaly(since: f64) -> PendingRow {
        PendingRow::Anomaly(Anomaly {
            pid: 1,
            name: "p".into(),
            kind: AnomalyKind::SustainedCpu,
            severity: Severity::Info,
            message: "m".into(),
            since,
        })
    }

    fn ts_list(b: &Batch) -> Vec<f64> {
        b.rows.iter().map(PendingRow::ts).collect()
    }

    #[test]
    fn empty_buffer_is_never_due() {
        let b = WriteBuffer::new(60.0, 100, 1 << 20);
        assert!(!b.is_due(0.0));
        assert!(!b.is_due(1e12));
        assert!(!b.is_full());
    }

    #[test]
    fn due_only_after_interval() {
        let mut b = WriteBuffer::new(60.0, 100, 1 << 20);
        b.push(sys(1000.0));
        assert!(!b.is_due(1000.0));
        assert!(!b.is_due(1059.9));
        assert!(b.is_due(1060.0));
    }

    #[test]
    fn drain_preserves_order() {
        let mut b = WriteBuffer::new(60.0, 100, 1 << 20);
        b.push(sys(1.0));
        b.push(event(2.0, "a"));
        b.push(procs(3.0, 2));
        b.push(anomaly(4.0));
        let batch = b.drain();
        assert_eq!(ts_list(&batch), vec![1.0, 2.0, 3.0, 4.0]);
        assert!(b.is_empty());
        assert_eq!(b.approx_bytes(), 0);
        assert_eq!(b.len(), 0);
    }

    #[test]
    fn restore_puts_batch_back_in_front_in_order() {
        let mut b = WriteBuffer::new(60.0, 100, 1 << 20);
        b.push(sys(1.0));
        b.push(sys(2.0));
        let batch = b.drain();
        b.push(sys(3.0));
        b.restore(batch);
        assert_eq!(ts_list(&b.drain()), vec![1.0, 2.0, 3.0]);
    }

    #[test]
    fn cap_drops_oldest_and_counts() {
        let mut b = WriteBuffer::new(60.0, 3, 1 << 20);
        for t in 1..=3 {
            assert_eq!(b.push(sys(f64::from(t))), PushOutcome::Accepted);
        }
        assert_eq!(b.push(sys(4.0)), PushOutcome::DroppedOldest(1));
        assert_eq!(b.dropped_total(), 1);
        assert_eq!(b.len(), 3);
        assert_eq!(ts_list(&b.drain()), vec![2.0, 3.0, 4.0]);
    }

    #[test]
    fn cap_by_bytes_drops_oldest() {
        let long = "x".repeat(4096);
        let mut b = WriteBuffer::new(60.0, 1_000_000, 10_000);
        let mut dropped = 0;
        for t in 0..10 {
            if let PushOutcome::DroppedOldest(n) = b.push(event(f64::from(t), &long)) {
                dropped += n;
            }
        }
        assert!(dropped > 0);
        assert!(b.approx_bytes() <= 10_000);
        assert_eq!(b.dropped_total(), dropped as u64);
        let batch = b.drain();
        // The newest event is still there.
        assert_eq!(*ts_list(&batch).last().unwrap(), 9.0);
    }

    #[test]
    fn restore_after_overflow_keeps_newest() {
        let mut b = WriteBuffer::new(60.0, 4, 1 << 20);
        for t in 1..=4 {
            b.push(sys(f64::from(t)));
        }
        let batch = b.drain();
        b.push(sys(5.0));
        b.push(sys(6.0));
        b.restore(batch);
        assert_eq!(b.len(), 4);
        assert_eq!(b.dropped_total(), 2);
        assert_eq!(ts_list(&b.drain()), vec![3.0, 4.0, 5.0, 6.0]);
    }

    proptest! {
        #[test]
        fn memory_stays_bounded_under_flood(
            max_rows in 1usize..200,
            max_bytes in 200usize..20_000,
            ops in proptest::collection::vec((0u8..4, 0u32..50, 0usize..2000), 0..300),
        ) {
            let mut b = WriteBuffer::new(60.0, max_rows, max_bytes);
            for (i, (kind, n, len)) in ops.into_iter().enumerate() {
                let ts = i as f64;
                let row = match kind {
                    0 => sys(ts),
                    1 => procs(ts, n),
                    2 => event(ts, &"c".repeat(len)),
                    _ => anomaly(ts),
                };
                b.push(row);
                prop_assert!(b.len() <= max_rows);
                prop_assert!(b.approx_bytes() <= max_bytes);
            }
        }
    }

    #[test]
    fn interval_is_clamped_30_to_3600() {
        assert_eq!(WriteBuffer::new(1.0, 10, 1000).interval_secs(), 30.0);
        assert_eq!(WriteBuffer::new(1e9, 10, 1000).interval_secs(), 3600.0);
        assert_eq!(WriteBuffer::new(120.0, 10, 1000).interval_secs(), 120.0);
        assert_eq!(WriteBuffer::new(f64::NAN, 10, 1000).interval_secs(), 30.0);
    }

    #[test]
    fn status_reports_rows_since_and_next_flush() {
        let mut b = WriteBuffer::new(60.0, 100, 1 << 20);
        let empty = b.status(10.0);
        assert_eq!(empty.rows, 0);
        assert_eq!(empty.since_ts, None);
        assert_eq!(empty.next_flush_ts, None);
        b.push(sys(100.0));
        b.push(procs(101.0, 3));
        let s = b.status(120.0);
        assert_eq!(s.rows, 4);
        assert_eq!(s.bytes, b.approx_bytes());
        assert_eq!(s.since_ts, Some(100.0));
        assert_eq!(s.next_flush_ts, Some(160.0));
        assert_eq!(s.dropped_total, 0);
        // Overdue: the next flush is now.
        assert_eq!(b.status(500.0).next_flush_ts, Some(500.0));
    }

    #[test]
    fn drain_resets_the_interval_origin() {
        let mut b = WriteBuffer::new(60.0, 100, 1 << 20);
        b.push(sys(100.0));
        assert!(b.is_due(160.0));
        b.drain();
        assert!(!b.is_due(160.0));
        b.push(sys(200.0));
        assert_eq!(b.status(200.0).since_ts, Some(200.0));
        assert!(!b.is_due(230.0));
        assert!(b.is_due(260.0));
    }

    #[test]
    fn five_minutes_of_default_rows_stay_under_100_kib() {
        // 5 min at the default cadence: ~60 system rows, ~6 process write windows of ~40
        // processes would be ~240 rows; use ~350 realistic rows in all.
        let mut b = WriteBuffer::new(300.0, 5_000, 1 << 20);
        for t in 0..60 {
            b.push(sys(f64::from(t)));
        }
        for t in 0..5 {
            b.push(procs(f64::from(t), 50));
        }
        for t in 0..40 {
            b.push(event(f64::from(t), "/usr/bin/some-program --flag value"));
        }
        assert!(b.len() >= 350);
        assert!(b.approx_bytes() < 100 * 1024, "{}", b.approx_bytes());
    }

    #[test]
    fn set_interval_applies_and_clamps() {
        let mut b = WriteBuffer::new(60.0, 100, 1 << 20);
        b.push(sys(0.0));
        b.set_interval(120.0);
        assert!(!b.is_due(119.0));
        assert!(b.is_due(120.0));
        b.set_interval(5.0);
        assert_eq!(b.interval_secs(), 30.0);
        b.set_interval(100_000.0);
        assert_eq!(b.interval_secs(), 3600.0);
    }

    #[test]
    fn set_caps_shrinks_by_dropping_oldest() {
        let mut b = WriteBuffer::new(60.0, 10, 1 << 20);
        for t in 1..=6 {
            b.push(sys(f64::from(t)));
        }
        b.set_caps(2, 1 << 20);
        assert_eq!(b.len(), 2);
        assert_eq!(b.dropped_total(), 4);
        assert_eq!(ts_list(&b.drain()), vec![5.0, 6.0]);
        // Growing the cap again drops nothing.
        b.set_caps(100, 1 << 20);
        assert_eq!(b.dropped_total(), 4);
    }

    #[test]
    fn is_full_at_80_percent_of_the_cap_and_drop_only_beyond_it() {
        let mut b = WriteBuffer::new(60.0, 10, 1 << 30);
        for t in 1..=7 {
            assert_eq!(b.push(sys(f64::from(t))), PushOutcome::Accepted);
        }
        assert!(!b.is_full());
        b.push(sys(8.0));
        assert!(b.is_full(), "8 of 10 rows is 80 %");
        assert_eq!(b.dropped_total(), 0);
        b.push(sys(9.0));
        b.push(sys(10.0));
        assert!(b.is_full());
        assert_eq!(b.dropped_total(), 0, "100 % still drops nothing");
        assert_eq!(b.push(sys(11.0)), PushOutcome::DroppedOldest(1));

        // Same threshold on bytes.
        let one = {
            let mut t = WriteBuffer::new(60.0, 100, 1 << 30);
            t.push(sys(0.0));
            t.approx_bytes()
        };
        let mut c = WriteBuffer::new(60.0, 1_000_000, one * 10);
        for t in 0..7 {
            c.push(sys(f64::from(t)));
        }
        assert!(!c.is_full());
        c.push(sys(7.0));
        assert!(c.is_full());
        assert_eq!(c.dropped_total(), 0);
    }

    #[test]
    fn len_counts_internal_rows_of_a_processes_row() {
        let mut b = WriteBuffer::new(60.0, 10, 1 << 20);
        b.push(procs(1.0, 4));
        b.push(sys(2.0));
        assert_eq!(b.len(), 5);
        // 4 + 1 + 8 = 13 > 10: the oldest entry (4 rows) goes.
        assert_eq!(b.push(procs(3.0, 8)), PushOutcome::DroppedOldest(5));
        assert_eq!(b.len(), 8);
        assert_eq!(b.dropped_total(), 5);
        // A single entry larger than the cap is trimmed to fit, oldest rows first.
        let mut c = WriteBuffer::new(60.0, 3, 1 << 20);
        assert_eq!(c.push(procs(1.0, 5)), PushOutcome::DroppedOldest(2));
        assert_eq!(c.len(), 3);
        let batch = c.drain();
        let PendingRow::Processes { rows, .. } = &batch.rows[0] else {
            panic!("expected processes row");
        };
        assert_eq!(rows.iter().map(|r| r.pid).collect::<Vec<_>>(), vec![2, 3, 4]);
    }

    #[test]
    fn non_finite_values_are_rejected_at_push() {
        let mut b = WriteBuffer::new(60.0, 100, 1 << 20);
        assert_eq!(b.push(sys(f64::NAN)), PushOutcome::Rejected);
        assert_eq!(b.push(sys(f64::INFINITY)), PushOutcome::Rejected);
        let mut s = SystemStats::default();
        s.cpu_total = f32::NAN;
        assert_eq!(b.push(PendingRow::System(s)), PushOutcome::Rejected);
        let mut bad = prow(1);
        bad.read_bps = f64::INFINITY;
        let row = PendingRow::Processes {
            ts: 1.0,
            rows: vec![prow(2), bad],
        };
        assert_eq!(b.push(row), PushOutcome::Rejected);
        let mut bad = prow(1);
        bad.cpu = f32::NAN;
        let row = PendingRow::Processes {
            ts: 1.0,
            rows: vec![bad],
        };
        assert_eq!(b.push(row), PushOutcome::Rejected);
        assert_eq!(b.push(anomaly(f64::NAN)), PushOutcome::Rejected);
        assert_eq!(b.dropped_total(), 6);
        assert!(b.is_empty());
        assert_eq!(b.push(sys(1.0)), PushOutcome::Accepted);
    }
}
