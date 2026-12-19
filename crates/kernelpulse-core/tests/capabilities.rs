use kernelpulse_core::access::{AccessSources, Source};
use kernelpulse_core::config::Os;
use kernelpulse_core::diag::capabilities::{
    CollectorState, METRIC_KEYS, PlatformEnv, REASON_KEYS, capabilities,
};
use kernelpulse_core::diag::{CapStatus, Capability};
use kernelpulse_core::gpu_usage::GpuSource;

/// The same source for the connections and for every kind of access.
fn access(source: Source) -> AccessSources {
    AccessSources {
        connections: source,
        camera: source,
        microphone: source,
        location: source,
    }
}

fn env(os: Os) -> PlatformEnv {
    PlatformEnv {
        os,
        is_admin: true,
        can_read_other_io: true,
        sensors_available: true,
        gpu_available: true,
        gpu_source: Some(match os {
            Os::Windows => GpuSource::EngineCounters,
            _ => GpuSource::DrmClients,
        }),
        collector: CollectorState::Absent,
        access: access(Source::Complete),
    }
}

fn with_collector(os: Os, collector: CollectorState) -> PlatformEnv {
    PlatformEnv {
        collector,
        ..env(os)
    }
}

fn find<'a>(caps: &'a [Capability], key: &str) -> &'a Capability {
    caps.iter()
        .find(|c| c.metric == key)
        .unwrap_or_else(|| panic!("missing capability {key}"))
}

#[test]
fn other_users_io_unavailable_without_admin_on_linux() {
    let caps = capabilities(&PlatformEnv {
        is_admin: false,
        can_read_other_io: false,
        ..env(Os::Linux)
    });
    let c = find(&caps, "io.other_users");
    assert_eq!(c.status, CapStatus::Unavailable);
    assert_eq!(c.reason.as_deref(), Some("needs_admin"));
}

#[test]
fn cpu_breakdown_unavailable_on_windows() {
    let caps = capabilities(&env(Os::Windows));
    let c = find(&caps, "cpu.breakdown");
    assert_eq!(c.status, CapStatus::Unavailable);
    assert_eq!(c.reason.as_deref(), Some("not_supported_on_os"));
}

#[test]
fn all_available_as_admin_linux() {
    let caps = capabilities(&env(Os::Linux));
    // Without a collector, nothing is recorded: the only line that does not depend on the rights.
    for c in caps.iter().filter(|c| c.metric != "collector.history") {
        assert_eq!(c.status, CapStatus::Available, "{}", c.metric);
        // The GPU line names its source.
        if c.metric != "gpu.usage" {
            assert_eq!(c.reason, None, "{}", c.metric);
        }
    }
}

#[test]
fn gpu_unavailable_gives_reason() {
    let caps = capabilities(&PlatformEnv {
        gpu_available: false,
        gpu_source: None,
        ..env(Os::Linux)
    });
    let c = find(&caps, "gpu.usage");
    assert_eq!(c.status, CapStatus::Unavailable);
    assert_eq!(c.reason.as_deref(), Some("no_gpu_detected"));
}

/// A source that is missing or limited is told with its reason, each measure on its own.
#[test]
fn access_sources_are_told_one_by_one() {
    let caps = capabilities(&PlatformEnv {
        access: AccessSources {
            connections: Source::Complete,
            camera: Source::Limited("needs_admin"),
            microphone: Source::Limited("through_sound_server"),
            location: Source::Missing("not_supported_on_os"),
        },
        ..env(Os::Linux)
    });
    let told = |key| {
        let c = find(&caps, key);
        (c.status, c.reason.as_deref())
    };
    assert_eq!(told("net.connections"), (CapStatus::Available, None));
    assert_eq!(
        told("access.camera"),
        (CapStatus::Partial, Some("needs_admin"))
    );
    assert_eq!(
        told("access.microphone"),
        (CapStatus::Partial, Some("through_sound_server"))
    );
    assert_eq!(
        told("access.location"),
        (CapStatus::Unavailable, Some("not_supported_on_os"))
    );
}

/// The reasons this very machine gives are ones the interface can translate.
#[test]
fn the_sources_of_this_machine_have_listed_reasons() {
    let s = kernelpulse_core::access::sources();
    for source in [s.connections, s.camera, s.microphone, s.location] {
        if let Source::Limited(reason) | Source::Missing(reason) = source {
            assert!(REASON_KEYS.contains(&reason), "unlisted reason {reason}");
        }
    }
}

#[test]
fn gpu_without_figures_is_not_called_absent() {
    let caps = capabilities(&PlatformEnv {
        gpu_source: None,
        ..env(Os::Windows)
    });
    let c = find(&caps, "gpu.usage");
    assert_eq!(c.status, CapStatus::Unavailable);
    assert_eq!(c.reason.as_deref(), Some("gpu_no_counters"));
}

#[test]
fn gpu_line_names_its_source_and_its_limits() {
    let line = |source, is_admin| {
        let caps = capabilities(&PlatformEnv {
            is_admin,
            gpu_source: Some(source),
            ..env(Os::Linux)
        });
        let c = find(&caps, "gpu.usage");
        (c.status, c.reason.clone().unwrap())
    };
    use CapStatus::{Available, Partial};
    assert_eq!(
        line(GpuSource::EngineCounters, false),
        (Available, "gpu_engine_counters".into())
    );
    assert_eq!(
        line(GpuSource::DrmClients, true),
        (Available, "gpu_drm_clients".into())
    );
    // Without administrator rights, only the programs of the user can be read.
    assert_eq!(
        line(GpuSource::DrmClients, false),
        (Partial, "gpu_drm_clients_own".into())
    );
    // A single figure for the whole computer, nothing per program.
    assert_eq!(
        line(GpuSource::BusyPercent, true),
        (Partial, "gpu_busy_percent".into())
    );
}

#[test]
fn all_keys_are_listed_in_constants() {
    let worst = PlatformEnv {
        os: Os::Windows,
        is_admin: false,
        can_read_other_io: false,
        sensors_available: false,
        gpu_available: false,
        gpu_source: None,
        collector: CollectorState::Absent,
        access: access(Source::Missing("no_access_records")),
    };
    let no_counters = PlatformEnv {
        gpu_available: true,
        ..worst
    };
    let total_only = PlatformEnv {
        gpu_source: Some(GpuSource::BusyPercent),
        ..worst
    };
    let own_programs = PlatformEnv {
        gpu_source: Some(GpuSource::DrmClients),
        ..worst
    };
    for e in [
        worst,
        no_counters,
        total_only,
        own_programs,
        with_collector(Os::Linux, CollectorState::Recording),
        with_collector(Os::Windows, CollectorState::WriteFailed),
        with_collector(Os::Windows, CollectorState::Connected),
        with_collector(Os::Windows, CollectorState::OtherVersion),
        with_collector(Os::Windows, CollectorState::Refused),
        env(Os::Linux),
        env(Os::Windows),
    ] {
        let caps = capabilities(&e);
        let metrics: Vec<&str> = caps.iter().map(|c| c.metric.as_str()).collect();
        assert_eq!(metrics, METRIC_KEYS, "every metric key, in order");
        for c in &caps {
            if let Some(r) = &c.reason {
                assert!(REASON_KEYS.contains(&r.as_str()), "unlisted reason {r}");
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn is_elevated_matches_euid_on_linux() {
    use kernelpulse_core::platform::user::is_elevated;
    // `unsafe` is only allowed under `platform/`: read the effective UID (second field of the
    // `Uid:` line: real, effective, saved, filesystem) from procfs instead of calling geteuid.
    let status = std::fs::read_to_string("/proc/self/status").expect("read /proc/self/status");
    let euid: u32 = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .and_then(|fields| fields.split_whitespace().nth(1))
        .and_then(|field| field.parse().ok())
        .expect("Uid line of /proc/self/status");
    assert_eq!(is_elevated(), euid == 0);
}

/// Windows refuses the temperatures to a program without administrator rights: that is not the
/// same as a computer without a sensor.
#[test]
fn refused_temperatures_are_not_called_absent() {
    let reason = |os, is_admin| {
        let caps = capabilities(&PlatformEnv {
            is_admin,
            sensors_available: false,
            ..env(os)
        });
        find(&caps, "sensors.temperature").reason.clone().unwrap()
    };
    assert_eq!(reason(Os::Windows, false), "sensors_need_admin");
    assert_eq!(reason(Os::Windows, true), "no_sensors_detected");
    assert_eq!(reason(Os::Linux, false), "no_sensors_detected");
}

/// While the collector measures, the rights of the interface say nothing about what it can read.
#[test]
fn the_rights_of_the_interface_do_not_speak_for_the_collector() {
    for os in [Os::Linux, Os::Windows] {
        for collector in [
            CollectorState::Connected,
            CollectorState::Recording,
            CollectorState::WriteFailed,
        ] {
            let seen_by = |is_admin| {
                capabilities(&PlatformEnv {
                    is_admin,
                    can_read_other_io: is_admin,
                    sensors_available: is_admin || os == Os::Linux,
                    access: AccessSources {
                        connections: match (os, is_admin) {
                            (Os::Linux, false) => Source::Limited("needs_admin"),
                            _ => Source::Complete,
                        },
                        ..access(Source::Complete)
                    },
                    ..with_collector(os, collector)
                })
            };
            let caps = seen_by(false);
            assert_eq!(caps, seen_by(true), "{os:?} {collector:?}");
            let io = find(&caps, "io.other_users");
            assert_eq!(io.status, CapStatus::Unknown);
            assert_eq!(io.reason.as_deref(), Some("collector_own_rights"));
            for c in &caps {
                assert_ne!(c.reason.as_deref(), Some("needs_admin"), "{}", c.metric);
            }
        }
    }
    // What no right changes is still said.
    let caps = capabilities(&PlatformEnv {
        access: AccessSources {
            camera: Source::Missing("no_device_detected"),
            ..access(Source::Complete)
        },
        ..with_collector(Os::Linux, CollectorState::Recording)
    });
    let camera = find(&caps, "access.camera");
    assert_eq!(camera.reason.as_deref(), Some("no_device_detected"));
}

/// On Linux the connections are one more thing the collector measures with its own rights: said
/// like the disk activity, not as a limit (Partial) that the interface found.
#[test]
fn the_connections_are_unknown_like_the_other_figures_of_the_collector() {
    for source in [Source::Complete, Source::Limited("needs_admin")] {
        let caps = capabilities(&PlatformEnv {
            access: AccessSources {
                connections: source,
                ..access(Source::Complete)
            },
            ..with_collector(Os::Linux, CollectorState::Recording)
        });
        let c = find(&caps, "net.connections");
        assert_eq!(c.status, CapStatus::Unknown, "{source:?}");
        assert_eq!(c.reason.as_deref(), Some("collector_own_rights"));
    }
}

#[test]
fn history_recording_follows_the_collector() {
    use CapStatus::{Available, Unavailable, Unknown};
    for (state, status, reason) in [
        (CollectorState::Recording, Available, None),
        (
            CollectorState::WriteFailed,
            Unavailable,
            Some("history_write_failed"),
        ),
        (
            CollectorState::Absent,
            Unavailable,
            Some("collector_not_running"),
        ),
        (
            CollectorState::Refused,
            Unavailable,
            Some("collector_refused"),
        ),
        (
            CollectorState::OtherVersion,
            Unknown,
            Some("collector_other_version"),
        ),
        (
            CollectorState::Searching,
            Unknown,
            Some("collector_state_pending"),
        ),
        (
            CollectorState::Connected,
            Unknown,
            Some("collector_state_pending"),
        ),
    ] {
        let caps = capabilities(&with_collector(Os::Windows, state));
        let c = find(&caps, "collector.history");
        assert_eq!(
            (c.status, c.reason.as_deref()),
            (status, reason),
            "{state:?}"
        );
    }
}
