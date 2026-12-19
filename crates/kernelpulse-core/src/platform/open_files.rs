//! Linux: what the open files of the processes tell, in one walk of `/proc/<pid>/fd`: their
//! connections (through `/proc/net/*`) and the camera and sound capture devices they hold.
//!
//! The parsing is compiled for the tests of every platform. The kernel lets a user read the
//! open files of their own processes only: the others are missing without administrator rights.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::model::Pid;

/// An open file that matters here.
#[derive(Debug, PartialEq, Eq)]
enum OpenFile {
    /// Inode of the socket.
    Socket(u64),
    Camera,
    /// Sound capture device.
    Capture,
}

/// Reads the target of a `/proc/<pid>/fd` link.
fn classify(target: &str) -> Option<OpenFile> {
    if let Some(rest) = target.strip_prefix("socket:[") {
        return Some(OpenFile::Socket(rest.strip_suffix(']')?.parse().ok()?));
    }
    if is_numbered(target.strip_prefix("/dev/video")) {
        return Some(OpenFile::Camera);
    }
    is_capture_device(target.strip_prefix("/dev/snd/")?).then_some(OpenFile::Capture)
}

fn is_numbered(rest: Option<&str>) -> bool {
    rest.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// ALSA names its devices `pcmC<card>D<device>` then `c` (capture) or `p` (playback).
fn is_capture_device(name: &str) -> bool {
    name.starts_with("pcm") && name.ends_with('c')
}

/// Inodes of the sockets of a `/proc/net/{tcp,tcp6,udp,udp6}` table: the established ones for
/// TCP (state `01`), all of them for UDP.
fn socket_inodes(table: &str, established_only: bool) -> impl Iterator<Item = u64> {
    table.lines().skip(1).filter_map(move |line| {
        let mut fields = line.split_ascii_whitespace();
        let state = fields.nth(3)?;
        let inode = fields.nth(5)?.parse().ok()?;
        (inode != 0 && (!established_only || state == "01")).then_some(inode)
    })
}

/// The process that records through a sound device, out of its
/// `/proc/asound/card*/pcm*c/sub*/status` (the owner may be a thread of it).
fn recording_owner(status: &str) -> Option<Pid> {
    let field = |name: &str| {
        status.lines().find_map(|l| {
            let (key, value) = l.split_once(':')?;
            (key.trim() == name).then(|| value.trim())
        })
    };
    (field("state")? == "RUNNING").then(|| field("owner_pid")?.parse().ok())?
}

/// What one walk found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct OpenFiles {
    /// Established TCP connections and open UDP endpoints of each process that has some. `None`
    /// when the connection tables are unreadable.
    pub connections: Option<BTreeMap<Pid, u32>>,
    pub cameras: BTreeSet<Pid>,
    /// Processes that hold a sound capture device open.
    pub captures: BTreeSet<Pid>,
    /// Some processes could not be read: they are missing above, which does not mean idle.
    pub partial: bool,
}

/// An open file `(process, link target)`, or a process whose open files are refused.
type OpenFileOf = Result<(Pid, String), Refused>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Refused;

/// Sorts the open files; a socket counts once per process, however many descriptors it has.
fn gather(
    files: impl IntoIterator<Item = OpenFileOf>,
    sockets: Option<&HashSet<u64>>,
) -> OpenFiles {
    let mut found = OpenFiles::default();
    let mut connections = BTreeMap::new();
    let mut counted = HashSet::new();
    for file in files {
        let Ok((pid, target)) = file else {
            found.partial = true;
            continue;
        };
        match classify(&target) {
            Some(OpenFile::Socket(inode)) => {
                if sockets.is_some_and(|s| s.contains(&inode)) && counted.insert((pid, inode)) {
                    *connections.entry(pid).or_insert(0) += 1;
                }
            }
            None => {}
            Some(OpenFile::Camera) => {
                found.cameras.insert(pid);
            }
            Some(OpenFile::Capture) => {
                found.captures.insert(pid);
            }
        }
    }
    found.connections = sockets.map(|_| connections);
    found
}

#[cfg(target_os = "linux")]
pub use linux::{camera_present, connections_readable, exe_of, recording_pids, scan};

#[cfg(target_os = "linux")]
mod linux {
    use std::fs;
    use std::io::ErrorKind;

    use super::*;

    /// Walks the open files of every process.
    pub fn scan() -> OpenFiles {
        gather(open_files(), sockets().as_ref())
    }

    /// Inodes of the sockets to count; `None` when the tables are unreadable.
    fn sockets() -> Option<HashSet<u64>> {
        let table = |name: &str| fs::read_to_string(format!("/proc/net/{name}"));
        let mut sockets = HashSet::new();
        sockets.extend(socket_inodes(&table("tcp").ok()?, true));
        sockets.extend(socket_inodes(&table("udp").ok()?, false));
        // Absent when IPv6 is disabled.
        sockets.extend(socket_inodes(&table("tcp6").unwrap_or_default(), true));
        sockets.extend(socket_inodes(&table("udp6").unwrap_or_default(), false));
        Some(sockets)
    }

    fn open_files() -> impl Iterator<Item = OpenFileOf> {
        names("/proc")
            .filter_map(|name| name.parse::<Pid>().ok())
            .flat_map(|pid| {
                let fds = fs::read_dir(format!("/proc/{pid}/fd"));
                // Not found: the process has just ended.
                let refused = fds.as_ref().is_err_and(|e| e.kind() != ErrorKind::NotFound);
                let files = fds.into_iter().flatten().flatten().filter_map(move |fd| {
                    let target = fs::read_link(fd.path()).ok()?;
                    Some(Ok((pid, target.into_os_string().into_string().ok()?)))
                });
                refused.then_some(Err(Refused)).into_iter().chain(files)
            })
    }

    /// Processes that record sound now, as ALSA tells it; `None` without sound capture device.
    pub fn recording_pids() -> Option<BTreeSet<Pid>> {
        let mut devices = names("/proc/asound")
            .filter(|card| is_numbered(card.strip_prefix("card")))
            .flat_map(|card| {
                let card = format!("/proc/asound/{card}");
                names(&card)
                    .filter(|pcm| is_capture_device(pcm))
                    .map(move |pcm| format!("{card}/{pcm}"))
                    .collect::<Vec<_>>()
            })
            .peekable();
        devices.peek()?;
        Some(
            devices
                .flat_map(|pcm| {
                    names(&pcm)
                        .map(|sub| format!("{pcm}/{sub}/status"))
                        .collect::<Vec<_>>()
                })
                .filter_map(|status| recording_owner(&fs::read_to_string(status).ok()?))
                .collect(),
        )
    }

    /// Whether the machine has a video device.
    pub fn camera_present() -> bool {
        names("/dev").any(|name| is_numbered(name.strip_prefix("video")))
    }

    /// Whether the connection tables can be read.
    pub fn connections_readable() -> bool {
        fs::File::open("/proc/net/tcp").is_ok() && fs::File::open("/proc/net/udp").is_ok()
    }

    /// Executable of `pid`, written as `ProcInfo::exe` is (without the mark of a replaced file).
    pub fn exe_of(pid: Pid) -> Option<String> {
        let path = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
        let path = path.to_string_lossy();
        Some(path.strip_suffix(" (deleted)").unwrap_or(&path).to_string())
    }

    /// Names of the entries of a folder; none when it cannot be read.
    fn names(dir: &str) -> impl Iterator<Item = String> + use<> {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_files_are_recognized_by_their_target() {
        assert_eq!(classify("socket:[4242]"), Some(OpenFile::Socket(4242)));
        assert_eq!(classify("/dev/video0"), Some(OpenFile::Camera));
        assert_eq!(classify("/dev/snd/pcmC0D0c"), Some(OpenFile::Capture));
        for other in [
            "socket:[x]",
            "pipe:[4242]",
            "/dev/video",
            "/dev/videos/a",
            "/dev/snd/pcmC0D0p",
            "/dev/snd/controlC0",
            "/home/a/dev/video0",
            "anon_inode:[eventfd]",
        ] {
            assert_eq!(classify(other), None, "{other}");
        }
    }

    const TCP: &str = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:0277 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 101 1 0 100 0 0 10 0
   1: 0100007F:A1B2 0100007F:0277 01 00000000:00000000 00:00000000 00000000  1000        0 102 1 0 20 4 30 10 -1
   2: 0100007F:A1B3 0100007F:0277 06 00000000:00000000 03:00000F9C 00000000     0        0 0 3 0
   broken line
";

    #[test]
    fn only_established_tcp_sockets_count_and_every_udp_one() {
        assert_eq!(socket_inodes(TCP, true).collect::<Vec<_>>(), [102]);
        assert_eq!(socket_inodes(TCP, false).collect::<Vec<_>>(), [101, 102]);
        assert_eq!(socket_inodes("", true).count(), 0);
    }

    #[test]
    fn a_socket_counts_once_per_process() {
        let files = [
            (10, "socket:[102]"),
            (10, "socket:[102]"),
            (10, "socket:[103]"),
            (11, "socket:[102]"),
            (12, "socket:[999]"),
            (12, "/dev/video0"),
            (13, "/dev/snd/pcmC0D0c"),
            (14, "/dev/null"),
        ]
        .map(|(pid, target)| Ok((pid, target.to_string())));
        let found = gather(files.clone(), Some(&HashSet::from([102, 103])));
        assert_eq!(found.connections, Some(BTreeMap::from([(10, 2), (11, 1)])));
        assert_eq!(found.cameras, BTreeSet::from([12]));
        assert_eq!(found.captures, BTreeSet::from([13]));
        assert!(!found.partial);
        // Unreadable tables are not "no connection".
        assert_eq!(gather(files, None).connections, None);
    }

    #[test]
    fn a_refused_process_makes_the_reading_partial() {
        let files = [Err(Refused), Ok((10, "socket:[102]".to_string()))];
        let found = gather(files, Some(&HashSet::from([102])));
        assert!(found.partial);
        assert_eq!(found.connections, Some(BTreeMap::from([(10, 1)])));
    }

    #[test]
    fn a_sound_device_has_an_owner_only_while_it_records() {
        let running = "state: RUNNING\nowner_pid   : 4321\ntrigger_time: 12.5\n";
        assert_eq!(recording_owner(running), Some(4321));
        assert_eq!(recording_owner(&running.replace("RUNNING", "SETUP")), None);
        assert_eq!(recording_owner("closed\n"), None);
        assert_eq!(recording_owner(""), None);
    }
}
