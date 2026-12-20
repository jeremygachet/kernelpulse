//! The tasks on disk: `jobs.json` in the data folder of the collector, written atomically and
//! read leniently. A file that cannot be understood is put aside as `jobs.json.bad` and an
//! empty list starts: the collector never stops on it, and never overwrites what it could not
//! read.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::jobs::machine::is_over;
use crate::jobs::{Conditions, JobInfo, JobKind, JobState, Trigger, UnknownSources};

/// Name of the file, in the data folder of the collector.
pub const FILE_NAME: &str = "jobs.json";
/// Version of the format of the file.
const FORMAT: u32 = 1;
/// Finished tasks (done, failed, cancelled) kept in the list, the newest first.
pub const KEPT_FINISHED: usize = 20;
/// A finished task is forgotten after this long (seconds).
pub const KEEP_FINISHED_SECS: f64 = 7.0 * 86_400.0;
/// Copies of unreadable files kept (`.bad`, `.bad.1`, ...).
const KEPT_COPIES: u32 = 5;

/// A task and the resume point of its work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobRecord {
    pub info: JobInfo,
    /// Written by the work (`JobWork::checkpoint`); empty before its first step.
    #[serde(default)]
    pub checkpoint: String,
}

/// Every task the collector knows.
#[derive(Debug, Clone, PartialEq)]
pub struct JobStore {
    /// Identifier of the next task: never reused, even after the task is forgotten.
    pub next_id: u64,
    pub records: Vec<JobRecord>,
}

impl Default for JobStore {
    fn default() -> Self {
        Self {
            next_id: 1,
            records: Vec::new(),
        }
    }
}

impl JobStore {
    /// Adds a task in the `Scheduled` state and returns its identifier.
    pub fn add(
        &mut self,
        kind: JobKind,
        trigger: Trigger,
        conditions: Conditions,
        now: f64,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.records.push(JobRecord {
            info: JobInfo {
                id,
                kind,
                state: JobState::Scheduled,
                progress: None,
                trigger,
                conditions,
                created: now,
                updated: now,
                unchecked: UnknownSources::default(),
            },
            checkpoint: String::new(),
        });
        id
    }

    pub fn find_mut(&mut self, id: u64) -> Option<&mut JobRecord> {
        self.records.iter_mut().find(|r| r.info.id == id)
    }

    /// Forgets the finished tasks that are too old, then the oldest ones beyond
    /// [`KEPT_FINISHED`]. A task that is not over is never forgotten.
    pub fn prune(&mut self, now: f64) {
        self.records
            .retain(|r| !is_over(&r.info.state) || now - r.info.updated <= KEEP_FINISHED_SECS);
        let mut finished: Vec<(f64, u64)> = self
            .records
            .iter()
            .filter(|r| is_over(&r.info.state))
            .map(|r| (r.info.updated, r.info.id))
            .collect();
        // Newest first; the identifier orders tasks that ended at the same time.
        finished.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
        let surplus: Vec<u64> = finished.iter().skip(KEPT_FINISHED).map(|f| f.1).collect();
        self.records.retain(|r| !surplus.contains(&r.info.id));
    }

    /// The text of the file.
    pub fn to_text(&self) -> String {
        let file = serde_json::json!({
            "format": FORMAT,
            "next_id": self.next_id,
            "jobs": self.records,
        });
        serde_json::to_string_pretty(&file).unwrap_or_default()
    }

    /// Reads a file. A record that cannot be read is skipped and counted; a file that is not
    /// a list of tasks at all is an error.
    pub fn from_text(text: &str) -> Result<(Self, usize), String> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
        let object = value.as_object().ok_or("not an object")?;
        let format = object.get("format").and_then(|f| f.as_u64()).unwrap_or(1);
        if format > u64::from(FORMAT) {
            return Err(format!("format {format}, written by a newer version"));
        }
        let list = object
            .get("jobs")
            .and_then(|j| j.as_array())
            .ok_or("no list of tasks")?;
        let mut store = JobStore::default();
        let mut skipped = 0;
        for entry in list {
            match serde_json::from_value::<JobRecord>(entry.clone()) {
                Ok(record) => store.records.push(record),
                Err(_) => skipped += 1,
            }
        }
        let highest = store.records.iter().map(|r| r.info.id).max().unwrap_or(0);
        let stored = object.get("next_id").and_then(|n| n.as_u64()).unwrap_or(1);
        store.next_id = stored.max(highest + 1);
        Ok((store, skipped))
    }
}

/// What reading the file gave.
#[derive(Debug)]
pub struct Opened {
    pub store: JobStore,
    /// False when the file exists and could be neither read nor put aside: it is left alone
    /// and nothing is written over it.
    pub writable: bool,
    /// What happened to the file, for the log.
    pub notes: Vec<String>,
}

/// Reads `path`. A missing file is an empty list. A file with an unreadable part is put aside
/// as `<name>.bad` (then `.bad.1`, ...) and what could be read is kept.
pub fn open(path: &Path) -> Opened {
    let mut opened = Opened {
        store: JobStore::default(),
        writable: true,
        notes: Vec::new(),
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return opened,
        Err(e) => {
            opened.writable = false;
            opened.notes.push(format!(
                "{} cannot be read, so it is left alone: {e}",
                path.display()
            ));
            return opened;
        }
    };
    let parsed = std::str::from_utf8(&bytes)
        .map_err(|e| format!("not valid text: {e}"))
        .and_then(JobStore::from_text);
    match parsed {
        Ok((store, 0)) => opened.store = store,
        Ok((store, skipped)) => {
            // What could be read is kept; the file as it was is kept too, since the next write
            // replaces it.
            opened.store = store;
            let copy = free_copy(path);
            match std::fs::copy(path, &copy) {
                Ok(_) => opened.notes.push(format!(
                    "{skipped} task(s) of {} could not be read; the file is kept as {}",
                    path.display(),
                    copy.display()
                )),
                Err(e) => {
                    opened.writable = false;
                    opened.notes.push(format!(
                        "{skipped} task(s) of {} could not be read and the file cannot be \
                         kept, so it is left alone: {e}",
                        path.display()
                    ));
                }
            }
        }
        Err(reason) => {
            let aside = free_copy(path);
            match std::fs::rename(path, &aside) {
                Ok(()) => opened.notes.push(format!(
                    "{} is unreadable ({reason}); put aside as {}, the list starts empty",
                    path.display(),
                    aside.display()
                )),
                Err(e) => {
                    opened.writable = false;
                    opened.notes.push(format!(
                        "{} is unreadable ({reason}) and cannot be put aside, so it is left \
                         alone: {e}",
                        path.display()
                    ));
                }
            }
        }
    }
    opened
}

/// `jobs.json` -> the first of `jobs.json.bad`, `.bad.1`, ... that is not taken; the last one
/// when all are (the first copy is the original damaged file: it is the one worth keeping).
fn free_copy(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let candidate = |n: u32| match n {
        0 => path.with_file_name(format!("{name}.bad")),
        n => path.with_file_name(format!("{name}.bad.{n}")),
    };
    (0..KEPT_COPIES)
        .map(candidate)
        .find(|p| !p.exists())
        .unwrap_or_else(|| candidate(KEPT_COPIES - 1))
}

/// Writes `text` to `path`: to a temporary file of the same folder, then renamed over the
/// target, so that a crash leaves the old file or the new one, never half of one.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    let result = (|| {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::WaitReason;

    const NOW: f64 = 1_700_000_000.0;

    fn store_with(n: usize) -> JobStore {
        let mut s = JobStore::default();
        for i in 0..n {
            s.add(
                JobKind::HistoryScan,
                Trigger::Now,
                Conditions::default(),
                NOW + i as f64,
            );
        }
        s
    }

    fn finish(s: &mut JobStore, id: u64, state: JobState, at: f64) {
        let r = s.find_mut(id).unwrap();
        r.info.state = state;
        r.info.updated = at;
    }

    #[test]
    fn add_numbers_the_tasks_and_plans_them() {
        let mut s = JobStore::default();
        let a = s.add(
            JobKind::BaselineRefresh,
            Trigger::WhenIdle,
            Conditions {
                only_on_ac: true,
                only_if_idle: false,
            },
            NOW,
        );
        let b = s.add(
            JobKind::HistoryScan,
            Trigger::Now,
            Conditions::default(),
            NOW,
        );
        assert_eq!((a, b), (1, 2));
        let info = &s.records[0].info;
        assert_eq!(info.state, JobState::Scheduled);
        assert_eq!(info.progress, None);
        assert_eq!((info.created, info.updated), (NOW, NOW));
        assert!(s.records[0].checkpoint.is_empty());
    }

    #[test]
    fn text_round_trips() {
        let mut s = store_with(3);
        s.find_mut(2).unwrap().checkpoint = "day=17".into();
        finish(&mut s, 3, JobState::Failed("disk".into()), NOW + 9.0);
        s.find_mut(1).unwrap().info.state = JobState::Waiting(WaitReason::OnBattery);
        s.find_mut(1).unwrap().info.progress = Some((4, 10));
        let (back, skipped) = JobStore::from_text(&s.to_text()).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(back, s);
    }

    #[test]
    fn a_record_that_cannot_be_read_is_skipped_and_the_others_kept() {
        let s = store_with(2);
        let mut value: serde_json::Value = serde_json::from_str(&s.to_text()).unwrap();
        value["jobs"][0]["info"]["kind"] = serde_json::json!("FutureKind");
        let (back, skipped) = JobStore::from_text(&value.to_string()).unwrap();
        assert_eq!(skipped, 1);
        assert_eq!(back.records.len(), 1);
        assert_eq!(back.records[0].info.id, 2);
        // The identifier of the lost task is not given again.
        assert_eq!(back.next_id, 3);
    }

    #[test]
    fn next_id_never_goes_below_the_highest_id() {
        let text = r#"{"format":1,"next_id":1,"jobs":[]}"#;
        assert_eq!(JobStore::from_text(text).unwrap().0.next_id, 1);
        let mut s = store_with(3);
        s.next_id = 1;
        let (back, _) = JobStore::from_text(&s.to_text()).unwrap();
        assert_eq!(back.next_id, 4);
    }

    #[test]
    fn what_is_not_a_list_of_tasks_is_an_error() {
        for text in ["", "not json", "[1,2]", r#"{"jobs": 3}"#, "{}"] {
            assert!(JobStore::from_text(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn a_missing_file_is_an_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        let opened = open(&dir.path().join(FILE_NAME));
        assert!(opened.store.records.is_empty());
        assert!(opened.writable);
        assert!(opened.notes.is_empty());
    }

    #[test]
    fn written_then_opened() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let s = store_with(2);
        write(&path, &s.to_text()).unwrap();
        let mut more = s.clone();
        more.add(
            JobKind::BaselineRefresh,
            Trigger::Now,
            Conditions::default(),
            NOW,
        );
        write(&path, &more.to_text()).unwrap();
        let opened = open(&path);
        assert_eq!(opened.store, more);
        assert!(opened.notes.is_empty());
        // Nothing is left of the temporary file.
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![FILE_NAME.to_string()]);
    }

    #[test]
    fn a_corrupt_file_is_put_aside_and_an_empty_list_starts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, b"{ this is not json").unwrap();
        let opened = open(&path);
        assert!(opened.store.records.is_empty());
        assert!(opened.writable);
        assert_eq!(opened.notes.len(), 1);
        assert!(!path.exists());
        let bad = dir.path().join("jobs.json.bad");
        assert_eq!(std::fs::read(&bad).unwrap(), b"{ this is not json");

        // A second corrupt file does not overwrite the first copy.
        std::fs::write(&path, b"again").unwrap();
        open(&path);
        assert_eq!(std::fs::read(&bad).unwrap(), b"{ this is not json");
        assert_eq!(
            std::fs::read(dir.path().join("jobs.json.bad.1")).unwrap(),
            b"again"
        );
    }

    #[test]
    fn a_file_with_one_bad_record_keeps_the_good_ones_and_a_copy_of_itself() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let mut value: serde_json::Value = serde_json::from_str(&store_with(2).to_text()).unwrap();
        value["jobs"][1]["info"]["state"] = serde_json::json!("Exploded");
        let text = value.to_string();
        std::fs::write(&path, &text).unwrap();
        let opened = open(&path);
        assert_eq!(opened.store.records.len(), 1);
        assert_eq!(opened.notes.len(), 1);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("jobs.json.bad")).unwrap(),
            text
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        // A folder where the file should be: it cannot be read, and it stays as it is.
        let path = dir.path().join(FILE_NAME);
        std::fs::create_dir(&path).unwrap();
        let opened = open(&path);
        assert!(opened.store.records.is_empty());
        assert!(!opened.writable);
        assert_eq!(opened.notes.len(), 1);
        assert!(path.is_dir());
        assert!(!dir.path().join("jobs.json.bad").exists());
    }

    #[test]
    fn prune_forgets_old_and_surplus_finished_tasks_only() {
        let mut s = store_with(KEPT_FINISHED + 6);
        // The first task is still running, the second is old and over, the others finished
        // just now.
        s.find_mut(1).unwrap().info.state = JobState::Running;
        let now = NOW + 10.0 * 86_400.0;
        finish(&mut s, 2, JobState::Done, NOW);
        for id in 3..=(KEPT_FINISHED as u64 + 6) {
            finish(&mut s, id, JobState::Cancelled, now - 100.0 + id as f64);
        }
        s.prune(now);
        let ids: Vec<u64> = s.records.iter().map(|r| r.info.id).collect();
        assert!(ids.contains(&1), "a live task stays");
        assert!(!ids.contains(&2), "too old");
        let finished = s
            .records
            .iter()
            .filter(|r| r.info.state == JobState::Cancelled)
            .count();
        assert_eq!(finished, KEPT_FINISHED);
        // The oldest of the finished ones went, the newest stayed.
        assert!(!ids.contains(&3));
        assert!(ids.contains(&(KEPT_FINISHED as u64 + 6)));
    }
}
