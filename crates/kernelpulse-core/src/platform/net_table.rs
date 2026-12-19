//! Connection tables of Windows, reduced to a number per process: no address leaves this module.

use std::collections::{BTreeMap, BTreeSet};

use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NOT_SUPPORTED, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP_STATE_ESTAB, MIB_TCP6ROW_OWNER_PID,
    MIB_TCPROW_OWNER_PID, MIB_UDP6ROW_OWNER_PID, MIB_UDPROW_OWNER_PID,
    TCP_TABLE_OWNER_PID_CONNECTIONS, UDP_TABLE_OWNER_PID,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};

use crate::model::Pid;

/// The table can grow between the call that gives its size and the one that fills it.
const MAX_ATTEMPTS: usize = 5;

/// Established TCP connections and open UDP ports of each process that has some. `None` when the
/// system refuses a table.
pub fn connections() -> Option<BTreeMap<Pid, u32>> {
    let established = MIB_TCP_STATE_ESTAB as u32;
    let tcp4 = tcp::<MIB_TCPROW_OWNER_PID>(AF_INET).ok()?;
    let tcp6 = if_supported(tcp::<MIB_TCP6ROW_OWNER_PID>(AF_INET6))?;
    let udp4 = udp::<MIB_UDPROW_OWNER_PID>(AF_INET).ok()?;
    let udp6 = if_supported(udp::<MIB_UDP6ROW_OWNER_PID>(AF_INET6))?;

    let tcp4 = tcp4.iter().map(|r| (r.dwState, r.dwOwningPid));
    let tcp6 = tcp6.iter().map(|r| (r.dwState, r.dwOwningPid));
    let udp4 = udp4.iter().map(|r| (r.dwOwningPid, r.dwLocalPort));
    let udp6 = udp6.iter().map(|r| (r.dwOwningPid, r.dwLocalPort));
    Some(count(
        tcp4.chain(tcp6)
            .filter(|&(state, _)| state == established)
            .map(|(_, pid)| pid),
        udp4.chain(udp6),
    ))
}

/// Counts the owners of the TCP connections and the UDP `(owner, port)` pairs. A socket open to
/// both IPv4 and IPv6 is in both tables: the same port of the same process counts once.
fn count(
    tcp: impl Iterator<Item = Pid>,
    udp: impl Iterator<Item = (Pid, u32)>,
) -> BTreeMap<Pid, u32> {
    let mut counts = BTreeMap::new();
    let ports: BTreeSet<(Pid, u32)> = udp.collect();
    for pid in tcp.chain(ports.into_iter().map(|(pid, _)| pid)) {
        *counts.entry(pid).or_insert(0) += 1;
    }
    counts
}

/// An IPv6 table: empty on a system without IPv6, `None` when it could not be read.
fn if_supported<R>(table: Result<Vec<R>, u32>) -> Option<Vec<R>> {
    match table {
        Err(ERROR_NOT_SUPPORTED) => Some(Vec::new()),
        table => table.ok(),
    }
}

/// A row of the tables read here: plain integers and byte arrays, 4-byte aligned, for which
/// every bit pattern is valid.
trait Row: Copy {}
impl Row for MIB_TCPROW_OWNER_PID {}
impl Row for MIB_TCP6ROW_OWNER_PID {}
impl Row for MIB_UDPROW_OWNER_PID {}
impl Row for MIB_UDP6ROW_OWNER_PID {}

fn tcp<R: Row>(family: u16) -> Result<Vec<R>, u32> {
    read_table(|buf, size| {
        // SAFETY: `buf` is null or points to `*size` writable bytes (see `read_table`).
        unsafe {
            GetExtendedTcpTable(
                buf.cast(),
                size,
                0,
                u32::from(family),
                TCP_TABLE_OWNER_PID_CONNECTIONS,
                0,
            )
        }
    })
}

fn udp<R: Row>(family: u16) -> Result<Vec<R>, u32> {
    read_table(|buf, size| {
        // SAFETY: `buf` is null or points to `*size` writable bytes (see `read_table`).
        unsafe {
            GetExtendedUdpTable(
                buf.cast(),
                size,
                0,
                u32::from(family),
                UDP_TABLE_OWNER_PID,
                0,
            )
        }
    })
}

/// Reads a table made of a row count (`u32`) followed by the rows. `fill` gets a null pointer
/// first, to ask for the size, then a buffer of the size it gave. The error is the code of the
/// system.
fn read_table<R: Row>(fill: impl Fn(*mut u32, &mut u32) -> u32) -> Result<Vec<R>, u32> {
    let mut size = 0u32;
    let mut buf: Vec<u32> = Vec::new();
    for _ in 0..MAX_ATTEMPTS {
        let ptr = if buf.is_empty() {
            std::ptr::null_mut()
        } else {
            buf.as_mut_ptr()
        };
        match fill(ptr, &mut size) {
            NO_ERROR if !buf.is_empty() => return Ok(rows(&buf)),
            ERROR_INSUFFICIENT_BUFFER => {
                // Room to spare: the table keeps growing while it is read.
                let wanted = (size as usize).saturating_add(slack(size as usize));
                buf = vec![0; wanted.div_ceil(4).max(1)];
                size = (buf.len() * 4) as u32;
            }
            rc => return Err(rc),
        }
    }
    Err(ERROR_INSUFFICIENT_BUFFER)
}

/// Extra bytes asked beyond the size the system reported: a quarter, and at least a page.
fn slack(size: usize) -> usize {
    (size / 4).max(4096)
}

/// The rows announced by the first word of `buf`, never more than it can hold.
fn rows<R: Row>(buf: &[u32]) -> Vec<R> {
    let Some((&count, data)) = buf.split_first() else {
        return Vec::new();
    };
    let room = std::mem::size_of_val(data) / std::mem::size_of::<R>();
    let start = data.as_ptr().cast::<R>();
    (0..room.min(count as usize))
        // SAFETY: `i < room`, so the row lies inside `data`; `Row` types accept any bit pattern;
        // the read does not depend on the alignment.
        .map(|i| unsafe { start.add(i).read_unaligned() })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, TcpStream, UdpSocket};

    use super::*;

    #[test]
    fn rows_never_read_past_the_buffer() {
        // Two complete rows of three words, although the count says nine.
        let read: Vec<MIB_UDPROW_OWNER_PID> = rows(&[9, 1, 2, 30, 4, 5, 60, 7]);
        let pids: Vec<u32> = read.iter().map(|r| r.dwOwningPid).collect();
        assert_eq!(pids, [30, 60]);
        assert!(rows::<MIB_UDPROW_OWNER_PID>(&[0, 1, 2, 3]).is_empty());
        assert!(rows::<MIB_UDPROW_OWNER_PID>(&[]).is_empty());
    }

    #[test]
    fn a_growing_table_is_read_again() {
        let calls = std::cell::Cell::new(0);
        let read: Result<Vec<MIB_UDPROW_OWNER_PID>, u32> = read_table(|buf, size| {
            calls.set(calls.get() + 1);
            if calls.get() < 3 {
                *size = 16 * calls.get();
                return ERROR_INSUFFICIENT_BUFFER;
            }
            assert!(*size >= 32, "the buffer holds what was asked for");
            // SAFETY: the buffer holds the 32 bytes asked for by the previous call.
            unsafe {
                buf.write(1);
                buf.add(3).write(77);
            }
            NO_ERROR
        });
        assert_eq!(
            read.expect("table").first().map(|r| r.dwOwningPid),
            Some(77)
        );
        let refused = read_table::<MIB_UDPROW_OWNER_PID>(|_, _| 5);
        assert_eq!(refused.err(), Some(5));
    }

    /// A table that gets longer between every two calls: a buffer of exactly the reported size
    /// is always too small by the next call, so the buffer needs some room to spare.
    #[test]
    fn a_table_that_grows_at_every_call_is_read_with_room_to_spare() {
        let needed = std::cell::Cell::new(400u32);
        let calls = std::cell::Cell::new(0);
        let read: Result<Vec<MIB_UDPROW_OWNER_PID>, u32> = read_table(|buf, size| {
            calls.set(calls.get() + 1);
            let now = needed.get();
            needed.set(now + 12);
            if buf.is_null() || *size < now {
                *size = now;
                return ERROR_INSUFFICIENT_BUFFER;
            }
            // SAFETY: the buffer holds `*size` bytes, at least four.
            unsafe { buf.write(0) };
            NO_ERROR
        });
        assert!(read.is_ok(), "gave up after {} calls", calls.get());
    }

    #[test]
    fn only_an_unsupported_table_means_no_ipv6() {
        assert_eq!(
            if_supported::<u8>(Err(ERROR_NOT_SUPPORTED)),
            Some(Vec::new())
        );
        assert_eq!(if_supported::<u8>(Err(5)), None);
        assert_eq!(if_supported(Ok(vec![1])), Some(vec![1]));
    }

    #[test]
    fn a_udp_port_open_to_both_protocols_counts_once() {
        let tcp = [10, 10, 11];
        let udp = [(10, 5353), (10, 5353), (10, 500), (12, 5353)];
        let counts = count(tcp.into_iter(), udp.into_iter());
        assert_eq!(counts, BTreeMap::from([(10, 4), (11, 1), (12, 1)]));
    }

    /// Loopback sockets of this very process: both ends of a TCP connection and a UDP endpoint
    /// count, a listening socket does not.
    #[test]
    fn counts_the_sockets_of_this_process() {
        let mine = || {
            connections()
                .expect("the tables are readable")
                .get(&std::process::id())
                .copied()
                .unwrap_or(0)
        };
        let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
        let client = TcpStream::connect(listener.local_addr().expect("address")).expect("connect");
        let server = listener.accept().expect("accept");
        let udp = UdpSocket::bind("127.0.0.1:0").expect("bind");
        assert!(mine() >= 3);
        drop((client, server, udp));
    }
}
