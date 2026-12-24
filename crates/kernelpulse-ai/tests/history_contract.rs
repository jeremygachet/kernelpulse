//! Contract of the history reads of lot 3b (R0): the caps of every query, the reader on an empty
//! store, the first answer of an investigation and the dependency rules of the crate.

use jiff::tz::TimeZone;
use kernelpulse_ai::history_tools::{
    CurveMeasure, EventKind, HistoryQuery, HistoryReader, ReadCx, StoreReader,
};
use kernelpulse_ai::investigate::{Investigation, Step};
use kernelpulse_core::history::store::Store;

#[test]
fn every_query_cap_saturates() {
    let curve = HistoryQuery::Curve {
        program: "app.exe".into(),
        measure: CurveMeasure::Memory,
        from: 0.0,
        to: 1.0,
        points: 200,
    }
    .clamped();
    assert!(matches!(curve, HistoryQuery::Curve { points: 48, .. }));

    let system = HistoryQuery::System {
        from: 0.0,
        to: 1.0,
        points: 255,
    }
    .clamped();
    assert!(matches!(system, HistoryQuery::System { points: 48, .. }));

    let instances = HistoryQuery::Instances {
        program: "app.exe".into(),
        from: 0.0,
        to: 1.0,
        points: 255,
    }
    .clamped();
    assert!(matches!(
        instances,
        HistoryQuery::Instances { points: 48, .. }
    ));

    let top = HistoryQuery::TopConsumers {
        from: 0.0,
        to: 1.0,
        limit: 99,
    }
    .clamped();
    assert!(matches!(top, HistoryQuery::TopConsumers { limit: 10, .. }));

    let events = HistoryQuery::Events {
        program: None,
        from: 0.0,
        to: 1.0,
        kinds: vec![EventKind::Start, EventKind::Exit],
        limit: 255,
    }
    .clamped();
    assert!(matches!(events, HistoryQuery::Events { limit: 50, .. }));

    let alerts = HistoryQuery::Alerts {
        program: None,
        from: 0.0,
        to: 1.0,
        limit: 255,
    }
    .clamped();
    assert!(matches!(alerts, HistoryQuery::Alerts { limit: 30, .. }));

    let daily = HistoryQuery::DailyMaxima {
        program: "app.exe".into(),
        days: 200,
    }
    .clamped();
    assert!(matches!(daily, HistoryQuery::DailyMaxima { days: 60, .. }));

    let timeline = HistoryQuery::TimelineAround {
        at: 0.0,
        window_secs: 999_999,
    }
    .clamped();
    assert!(matches!(
        timeline,
        HistoryQuery::TimelineAround {
            window_secs: 7_200,
            ..
        }
    ));
}

#[test]
fn caps_below_the_limit_are_kept() {
    let top = HistoryQuery::TopConsumers {
        from: 0.0,
        to: 1.0,
        limit: 4,
    }
    .clamped();
    assert!(matches!(top, HistoryQuery::TopConsumers { limit: 4, .. }));
}

fn one_of_each() -> Vec<HistoryQuery> {
    let program = || "app.exe".to_string();
    vec![
        HistoryQuery::Curve {
            program: program(),
            measure: CurveMeasure::Cpu,
            from: 0.0,
            to: 1.0,
            points: 12,
        },
        HistoryQuery::System {
            from: 0.0,
            to: 1.0,
            points: 12,
        },
        HistoryQuery::TopConsumers {
            from: 0.0,
            to: 1.0,
            limit: 5,
        },
        HistoryQuery::Instances {
            program: program(),
            from: 0.0,
            to: 1.0,
            points: 12,
        },
        HistoryQuery::Events {
            program: Some(program()),
            from: 0.0,
            to: 1.0,
            kinds: vec![EventKind::Start],
            limit: 10,
        },
        HistoryQuery::Alerts {
            program: None,
            from: 0.0,
            to: 1.0,
            limit: 10,
        },
        HistoryQuery::ExecutableChanges {
            program: program(),
            since: 0.0,
        },
        HistoryQuery::DailyMaxima {
            program: program(),
            days: 7,
        },
        HistoryQuery::TimelineAround {
            at: 0.5,
            window_secs: 60,
        },
        HistoryQuery::Usual { program: program() },
    ]
}

#[test]
fn every_query_gets_an_outcome_on_an_empty_store() {
    let reader = StoreReader::from_store(Store::open_in_memory().unwrap());
    let zone = TimeZone::UTC;
    let cx = ReadCx {
        zone: &zone,
        private_words: &[],
        written_until: None,
        now: 1_000.0,
        oldest: None,
    };
    for query in one_of_each() {
        let outcome = reader.run(&query.clamped(), &cx);
        assert_eq!(outcome.rows, 0, "an empty store has no rows");
        assert!(!outcome.truncated);
    }
}

#[test]
fn a_plain_answer_is_final() {
    let mut investigation = Investigation::new(3);
    let answer = "Probable cause: the parent restarted 40 minutes ago.";
    match investigation.step(answer, None, 1_000.0) {
        Step::Final(text) => assert_eq!(text, answer),
        _ => panic!("a plain answer must end the investigation"),
    }
}

/// The keys of one dependency table of `Cargo.toml`, without the `.workspace` suffix.
fn dependency_keys(manifest: &str, table: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut in_table = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_table = line == format!("[{table}]");
            continue;
        }
        if let (true, Some((key, _))) = (in_table, line.split_once('=')) {
            let name = key.trim().split('.').next().unwrap_or_default();
            keys.push(name.to_string());
        }
    }
    keys.sort();
    keys
}

#[test]
fn the_crate_still_does_not_depend_on_the_app() {
    let manifest = include_str!("../Cargo.toml");
    for table in ["dependencies", "dev-dependencies"] {
        assert!(
            !dependency_keys(manifest, table).contains(&"kernelpulse".to_string()),
            "kernelpulse-ai must not depend on kernelpulse ({table})"
        );
    }
}

#[test]
fn the_dependencies_are_the_ones_of_lot_3() {
    let manifest = include_str!("../Cargo.toml");
    assert_eq!(
        dependency_keys(manifest, "dependencies"),
        [
            "anyhow",
            "jiff",
            "kernelpulse-core",
            "log",
            "serde",
            "serde_json",
            "thiserror",
            "ureq",
        ]
    );
}
