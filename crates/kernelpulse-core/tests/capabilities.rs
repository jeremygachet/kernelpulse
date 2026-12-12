use kernelpulse_core::config::Os;
use kernelpulse_core::diag::capabilities::{METRIC_KEYS, PlatformEnv, REASON_KEYS, capabilities};
use kernelpulse_core::diag::{CapStatus, Capability};

fn env(os: Os) -> PlatformEnv {
    PlatformEnv {
        os,
        is_admin: true,
        can_read_other_io: true,
        sensors_available: true,
        gpu_available: true,
        collector_running: true,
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
    for c in &caps {
        assert_eq!(c.status, CapStatus::Available, "{}", c.metric);
        assert_eq!(c.reason, None, "{}", c.metric);
    }
}

#[test]
fn gpu_unavailable_gives_reason() {
    let caps = capabilities(&PlatformEnv {
        gpu_available: false,
        ..env(Os::Linux)
    });
    let c = find(&caps, "gpu.usage");
    assert_eq!(c.status, CapStatus::Unavailable);
    assert_eq!(c.reason.as_deref(), Some("no_gpu_detected"));
}

#[test]
fn all_keys_are_listed_in_constants() {
    let worst = PlatformEnv {
        os: Os::Windows,
        is_admin: false,
        can_read_other_io: false,
        sensors_available: false,
        gpu_available: false,
        collector_running: false,
    };
    for e in [worst, env(Os::Linux), env(Os::Windows)] {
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
    // SAFETY: geteuid has no preconditions and cannot fail.
    let root = unsafe { libc::geteuid() } == 0;
    assert_eq!(is_elevated(), root);
}
