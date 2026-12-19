//! The background tasks over IPC: `Request::Jobs` and `Request::JobControl` reach the host of
//! the collector, and without a host the server answers no task and an error.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, RwLock};

use kernelpulse_core::config::Settings;
use kernelpulse_core::ipc::client::{IpcClient, PeerPolicy};
use kernelpulse_core::ipc::server::{IpcServer, JobsAccess, ServerConfig};
use kernelpulse_core::ipc::transport::Endpoint;
use kernelpulse_core::ipc::{LiveState, Request, Response};
use kernelpulse_core::jobs::{Conditions, JobAction, JobHost, JobKind, JobState, Trigger};

const NOW: f64 = 1_700_000_000.0;

fn genuine() -> PeerPolicy {
    PeerPolicy::path_only([std::env::current_exe().unwrap()])
}

fn endpoint(dir: &Path) -> Endpoint {
    let name = format!(
        "kernelpulse-test-{}",
        dir.file_name().unwrap().to_string_lossy()
    );
    Endpoint::in_dir(dir, &name)
}

struct Rig {
    // Field order is drop order: the server goes first, its folder last.
    _server: IpcServer,
    _dir: tempfile::TempDir,
    endpoint: Endpoint,
}

fn rig(jobs: Option<Arc<dyn JobsAccess>>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = endpoint(dir.path());
    let mut config = ServerConfig::new(
        Arc::new(RwLock::new(LiveState::default())),
        Arc::new(AtomicU32::new(5000)),
        Arc::new(RwLock::new(Settings::default())),
        Arc::new(AtomicBool::new(false)),
    );
    config.endpoint = endpoint.clone();
    config.jobs = jobs;
    Rig {
        _server: IpcServer::start(config).expect("the server starts"),
        _dir: dir,
        endpoint,
    }
}

impl Rig {
    fn connect(&self) -> IpcClient {
        IpcClient::connect(&self.endpoint, &genuine()).expect("a genuine client connects")
    }
}

#[test]
fn the_list_of_tasks_is_served_and_actions_change_it() {
    let host = Arc::new(JobHost::new());
    let id = host
        .submit(
            JobKind::HistoryScan,
            Trigger::Now,
            Conditions::default(),
            NOW,
        )
        .unwrap();
    let rig = rig(Some(host.clone()));
    let mut client = rig.connect();

    let Response::Jobs(list) = client.request(&Request::Jobs).unwrap() else {
        panic!("a list of tasks is expected");
    };
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, id);
    assert_eq!(list[0].kind, JobKind::HistoryScan);
    assert_eq!(list[0].state, JobState::Scheduled);

    // An action answers the list as it is afterwards.
    let suspend = Request::JobControl {
        id,
        action: JobAction::Suspend,
    };
    let Response::Jobs(list) = client.request(&suspend).unwrap() else {
        panic!("a list of tasks is expected");
    };
    assert_eq!(list[0].state, JobState::Suspended);
    assert_eq!(host.list()[0].state, JobState::Suspended);

    let cancel = Request::JobControl {
        id,
        action: JobAction::Cancel,
    };
    let Response::Jobs(list) = client.request(&cancel).unwrap() else {
        panic!("a list of tasks is expected");
    };
    assert_eq!(list[0].state, JobState::Cancelled);
}

#[test]
fn an_action_that_cannot_be_done_answers_why() {
    let host = Arc::new(JobHost::new());
    let rig = rig(Some(host));
    let mut client = rig.connect();
    let unknown = Request::JobControl {
        id: 99,
        action: JobAction::Suspend,
    };
    match client.request(&unknown).unwrap() {
        Response::Error(reason) => assert!(reason.contains("99"), "{reason}"),
        other => panic!("{other:?}"),
    }
    // The connection stays usable after an error.
    assert!(matches!(
        client.request(&Request::Jobs).unwrap(),
        Response::Jobs(list) if list.is_empty()
    ));
}

#[test]
fn without_a_host_there_is_no_task_and_no_action() {
    let rig = rig(None);
    let mut client = rig.connect();
    assert_eq!(
        client.request(&Request::Jobs).unwrap(),
        Response::Jobs(Vec::new())
    );
    let request = Request::JobControl {
        id: 1,
        action: JobAction::Resume,
    };
    assert!(matches!(
        client.request(&request).unwrap(),
        Response::Error(_)
    ));
}
