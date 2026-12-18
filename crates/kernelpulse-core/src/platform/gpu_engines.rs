//! Reading the Windows "GPU Engine" performance counters.
//!
//! Through the Perflib interface rather than PDH: PDH finds a counter by its name, and for that
//! loads the names of every counter of the system, 8 MB that it never gives back. Here the
//! counter is designated by number, which does not depend on the language of Windows either.

use windows_sys::Wdk::Graphics::Direct3D::{
    D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO, D3DKMTCloseAdapter,
    D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, KMTQAITYPE_ADAPTERTYPE,
};
use windows_sys::Win32::Foundation::{
    ERROR_NOT_ENOUGH_MEMORY, ERROR_SUCCESS, HANDLE, LUID, STATUS_SUCCESS,
};
use windows_sys::Win32::System::Performance::{
    PERF_COUNTER_IDENTIFIER, PerfAddCounters, PerfCloseQueryHandle, PerfOpenQueryHandle,
    PerfQueryCounterData,
};
use windows_sys::core::GUID;

/// The "GPU Engine" counter set.
const GPU_ENGINE: GUID = GUID::from_u128(0x978c167d_4764_4d9c_9824_14747351dc81);
/// "Utilization Percentage": the cumulative busy time of the engine, in units of 100 ns.
const BUSY_TIME: u32 = 2;

/// What `PerfAddCounters` takes: the identifier, then the name of the wanted instances, padded to
/// a multiple of 8 bytes.
#[repr(C)]
struct Wanted {
    id: PERF_COUNTER_IDENTIFIER,
    instances: [u16; 4],
}

/// An open query on the busy time of every GPU engine for every process. Closed when dropped.
pub struct EngineQuery {
    handle: HANDLE,
    /// Kept from one reading to the next. `u64` for the alignment of the data.
    buffer: Vec<u64>,
}

// SAFETY: a Perflib query is not tied to the thread that opened it, and it is only used through
// `&mut self`: never from two threads at once.
unsafe impl Send for EngineQuery {}

impl Drop for EngineQuery {
    fn drop(&mut self) {
        // SAFETY: `handle` was opened by `open_set`, is closed only here and not used afterwards.
        unsafe { PerfCloseQueryHandle(self.handle) };
    }
}

impl EngineQuery {
    /// `None` when Windows has no such counters.
    pub fn open() -> Option<Self> {
        Self::open_set(GPU_ENGINE)
    }

    fn open_set(set: GUID) -> Option<Self> {
        let mut handle: HANDLE = std::ptr::null_mut();
        // SAFETY: a null machine name means this one; `handle` is a valid out pointer.
        if unsafe { PerfOpenQueryHandle(std::ptr::null(), &mut handle) } != ERROR_SUCCESS {
            return None;
        }
        // From here on, dropping `query` closes the handle.
        let query = Self {
            handle,
            buffer: Vec::new(),
        };
        let size = size_of::<Wanted>() as u32;
        let mut wanted = Wanted {
            id: PERF_COUNTER_IDENTIFIER {
                CounterSetGuid: set,
                Status: 0,
                Size: size,
                CounterId: BUSY_TIME,
                InstanceId: u32::MAX,
                Index: 0,
                Reserved: 0,
            },
            instances: [u16::from(b'*'), 0, 0, 0],
        };
        // SAFETY: the handle is open; the pointer covers the whole of `wanted`, `size` bytes, whose
        // layout is the documented one. The call only writes the status of the identifier.
        let added = unsafe { PerfAddCounters(query.handle, (&raw mut wanted).cast(), size) };
        (added == ERROR_SUCCESS && wanted.id.Status == ERROR_SUCCESS).then_some(query)
    }

    /// The current counters, as the block of data `gpu_usage::parse_engine_times` reads. `None`
    /// when they do not answer.
    pub fn read(&mut self) -> Option<&[u8]> {
        // The size changes with the processes: a few tries, in case it grows in between.
        for _ in 0..4 {
            let room = u32::try_from(size_of_val(self.buffer.as_slice())).ok()?;
            let mut size = 0u32;
            // SAFETY: the buffer has `room` writable bytes, aligned to 8 (with a size of 0, it is
            // not written to); `size` is a valid out pointer.
            let status = unsafe {
                PerfQueryCounterData(
                    self.handle,
                    self.buffer.as_mut_ptr().cast(),
                    room,
                    &mut size,
                )
            };
            match status {
                ERROR_SUCCESS => {
                    // SAFETY: the buffer is initialised over its whole length (zeroed when
                    // resized), and the slice is cut to that length.
                    let bytes = unsafe {
                        std::slice::from_raw_parts(self.buffer.as_ptr().cast::<u8>(), room as usize)
                    };
                    return bytes.get(..size as usize);
                }
                ERROR_NOT_ENOUGH_MEMORY => {
                    // Some room, to avoid growing again for each new process.
                    let needed = (size as usize).div_ceil(size_of::<u64>());
                    self.buffer.resize(needed + needed / 4, 0);
                }
                _ => return None,
            }
        }
        None
    }
}

/// Whether an adapter, designated by its LUID (high and low parts), draws with the processor: the
/// "Microsoft Basic Render Driver". `None` when Windows does not say.
pub fn is_software_adapter((high, low): (i32, u32)) -> Option<bool> {
    /// `SoftwareDevice`, third bit of `D3DKMT_ADAPTERTYPE`.
    const SOFTWARE_DEVICE: u32 = 1 << 2;

    let mut opened = D3DKMT_OPENADAPTERFROMLUID {
        AdapterLuid: LUID {
            LowPart: low,
            HighPart: high,
        },
        hAdapter: 0,
    };
    // SAFETY: `opened` is a valid structure, read for the LUID and written with the handle.
    if unsafe { D3DKMTOpenAdapterFromLuid(&mut opened) } != STATUS_SUCCESS {
        return None;
    }
    let mut kind = 0u32;
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: opened.hAdapter,
        Type: KMTQAITYPE_ADAPTERTYPE,
        pPrivateDriverData: (&raw mut kind).cast(),
        PrivateDriverDataSize: size_of_val(&kind) as u32,
    };
    // SAFETY: the adapter is open, and the data pointer covers the whole of `kind`, the 32 bits of
    // flags this type of query writes.
    let status = unsafe { D3DKMTQueryAdapterInfo(&mut query) };
    let close = D3DKMT_CLOSEADAPTER {
        hAdapter: opened.hAdapter,
    };
    // SAFETY: the handle was opened above, is closed only here and not used afterwards.
    unsafe { D3DKMTCloseAdapter(&close) };
    (status == STATUS_SUCCESS).then_some(kind & SOFTWARE_DEVICE != 0)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

    use super::*;
    use crate::gpu_usage::{adapter_luid, parse_engine_instance, parse_engine_times};

    #[test]
    fn missing_counter_set_gives_no_query() {
        assert!(EngineQuery::open_set(GUID::from_u128(0x1234)).is_none());
    }

    #[test]
    fn unknown_adapter_is_not_classified() {
        assert_eq!(is_software_adapter((0x7fff_ffff, 1)), None);
    }

    #[test]
    #[ignore = "prints the adapters of this machine for a person to read"]
    fn adapters_of_this_machine() {
        let mut query = EngineQuery::open().expect("counters");
        let times = parse_engine_times(query.read().expect("counters")).expect("counters");
        let adapters: BTreeSet<&str> = times
            .busy
            .keys()
            .filter_map(|name| parse_engine_instance(name))
            .map(|i| i.adapter)
            .collect();
        for adapter in adapters {
            let software = adapter_luid(adapter).and_then(is_software_adapter);
            println!("{adapter}: software {software:?}");
            assert!(software.is_some(), "{adapter}");
        }
    }

    fn handle_count() -> u32 {
        let mut count = 0;
        // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing, and `count` is
        // a valid out pointer.
        let ok = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) };
        assert_ne!(ok, 0);
        count
    }

    #[test]
    #[ignore = "counts the handles of the whole process: run it alone"]
    fn opening_and_closing_leaks_no_handle() {
        let cycle = |set| {
            if let Some(mut query) = EngineQuery::open_set(set) {
                let times = query.read().and_then(parse_engine_times).expect("counters");
                let name = times.busy.keys().next().expect("an instance");
                let adapter = parse_engine_instance(name).expect("a name").adapter;
                is_software_adapter(adapter_luid(adapter).expect("a LUID"));
            }
        };
        // The first one loads libraries that stay.
        cycle(GPU_ENGINE);
        let before = handle_count();
        for _ in 0..30 {
            cycle(GPU_ENGINE);
            cycle(GUID::from_u128(0x1234));
        }
        let after = handle_count();
        println!("handles: {before} -> {after}");
        assert!(after <= before + 3, "{before} -> {after}");
    }

    /// A query kept open lists the same processes as a new one, while the processes of the machine
    /// come and go.
    #[test]
    #[ignore = "needs a GPU, and a program using it that starts and stops within a minute"]
    fn open_query_follows_the_processes() {
        fn pids(query: &mut EngineQuery) -> BTreeSet<u32> {
            let times = parse_engine_times(query.read().expect("counters")).expect("counters");
            times
                .busy
                .keys()
                .filter_map(|name| parse_engine_instance(name))
                .map(|i| i.pid)
                .collect()
        }
        let mut kept = EngineQuery::open().expect("counters");
        let first = pids(&mut kept);
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut seen = BTreeSet::new();
        let mut stopped = false;
        while !stopped && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(200));
            let now = pids(&mut kept);
            seen.extend(now.difference(&first).copied());
            stopped = !seen.is_subset(&now);
        }
        println!("started: {seen:?}, one of them stopped: {stopped}");
        let mut fresh = EngineQuery::open().expect("counters");
        assert_eq!(pids(&mut kept), pids(&mut fresh));
        assert!(stopped, "no program started then stopped using the GPU");
    }
}
