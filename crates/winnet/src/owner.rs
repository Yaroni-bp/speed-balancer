//! Connection owners (L06, ARCHITECTURE §16.4): TCP/UDP owner tables with PIDs (IPv4 + IPv6) and the image
//! path of a PID. Read-only, query-limited handles; used unelevated by the app and elevated by the helper.
//! Blocks on FFI: call via `spawn_blocking`.

use std::ffi::c_void;
use std::io;
use std::mem::offset_of;
use std::os::windows::io::OwnedHandle;

use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID,
    MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, MIB_UDP6ROW_OWNER_PID, MIB_UDP6TABLE_OWNER_PID,
    MIB_UDPROW_OWNER_PID, MIB_UDPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;

use crate::leftovers::running_since;
use crate::pipe_security::process_image as handle_image;
use crate::win::{open_process, win_err};

/// Hard cap of one owner-table buffer.
const MAX_TABLE_BYTES: u32 = 16 * 1024 * 1024;
/// Sized calls after the first size query (the table can grow in between).
const TABLE_RETRIES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Proto {
    Tcp,
    Udp,
}

/// Local port in host byte order.
pub type LocalPort = u16;
pub type Pid = u32;

/// The idle/TIME_WAIT owner (0) and System (4): they own endpoints but never an app connection,
/// and have no image path.
pub const SYSTEM_PIDS: [Pid; 2] = [0, 4];

/// Every TCP (any state) and UDP endpoint with its owning PID, IPv4 then IPv6.
pub fn connection_owners() -> io::Result<Vec<(Proto, LocalPort, Pid)>> {
    let mut out = Vec::new();
    out.extend(rows(
        Proto::Tcp,
        AF_INET,
        offset_of!(MIB_TCPTABLE_OWNER_PID, table),
        |r: &MIB_TCPROW_OWNER_PID| (r.dwLocalPort, r.dwOwningPid),
    )?);
    out.extend(rows(
        Proto::Tcp,
        AF_INET6,
        offset_of!(MIB_TCP6TABLE_OWNER_PID, table),
        |r: &MIB_TCP6ROW_OWNER_PID| (r.dwLocalPort, r.dwOwningPid),
    )?);
    out.extend(rows(
        Proto::Udp,
        AF_INET,
        offset_of!(MIB_UDPTABLE_OWNER_PID, table),
        |r: &MIB_UDPROW_OWNER_PID| (r.dwLocalPort, r.dwOwningPid),
    )?);
    out.extend(rows(
        Proto::Udp,
        AF_INET6,
        offset_of!(MIB_UDP6TABLE_OWNER_PID, table),
        |r: &MIB_UDP6ROW_OWNER_PID| (r.dwLocalPort, r.dwOwningPid),
    )?);
    Ok(out)
}

/// One owner table: `dwNumEntries` then `Row`s starting at `rows_at`.
fn rows<Row>(
    proto: Proto,
    family: u16,
    rows_at: usize,
    pick: impl Fn(&Row) -> (u32, u32),
) -> io::Result<Vec<(Proto, LocalPort, Pid)>> {
    let buf = table(proto, family)?;
    let bytes = buf.len() * size_of::<u64>();
    let base = buf.as_ptr().cast::<u8>();
    // SAFETY: the OS wrote a table starting with a u32 count; `buf` is 8-aligned and at least 4 bytes.
    let count = unsafe { base.cast::<u32>().read() } as usize;
    let fits = bytes.saturating_sub(rows_at) / size_of::<Row>();
    let first = base.wrapping_add(rows_at).cast::<Row>();
    Ok((0..count.min(fits))
        .map(|i| {
            // SAFETY: `i` < the number of whole rows inside `buf`; rows are 4-aligned at `rows_at`.
            let (port, pid) = pick(unsafe { &*first.add(i) });
            // The low 16 bits hold the port in network byte order.
            (proto, u16::from_be(port as u16), pid)
        })
        .collect())
}

/// Buffer sized from the API: one size query, then ≤ `TABLE_RETRIES` sized calls, ≤ 16 MiB.
fn table(proto: Proto, family: u16) -> io::Result<Vec<u64>> {
    let mut size = 0u32;
    let mut buf: Vec<u64> = Vec::new();
    for _ in 0..=TABLE_RETRIES {
        let rc = fetch(proto, family, buf.as_mut_ptr().cast(), &mut size);
        match rc {
            NO_ERROR if !buf.is_empty() => return Ok(buf),
            NO_ERROR | ERROR_INSUFFICIENT_BUFFER if size <= MAX_TABLE_BYTES => {
                // u64 elements keep the buffer 8-aligned for the table structs; never empty.
                buf = vec![0u64; (size as usize).div_ceil(size_of::<u64>()).max(1)];
                size = (buf.len() * size_of::<u64>()) as u32;
            }
            ERROR_INSUFFICIENT_BUFFER => return Err(io::Error::other("owner table too large")),
            code => return Err(win_err(code)),
        }
    }
    Err(win_err(ERROR_INSUFFICIENT_BUFFER))
}

fn fetch(proto: Proto, family: u16, buf: *mut c_void, size: &mut u32) -> u32 {
    let af = u32::from(family);
    // SAFETY: `buf` is null with `*size == 0` or writable for `*size` bytes; the OS updates `size`.
    unsafe {
        match proto {
            Proto::Tcp => GetExtendedTcpTable(buf, size, 0, af, TCP_TABLE_OWNER_PID_ALL, 0),
            Proto::Udp => GetExtendedUdpTable(buf, size, 0, af, UDP_TABLE_OWNER_PID, 0),
        }
    }
}

/// Image path of `pid` (`QueryFullProcessImageNameW`, Win32 form). `None` when the process is gone, may
/// not be queried, or the path is not valid UTF-16. The handle is closed on every path.
pub fn process_image(pid: Pid) -> Option<String> {
    ProcessQuery::open(pid)?.image()
}

/// One `PROCESS_QUERY_LIMITED_INFORMATION` handle: creation time and image path both come from it, so a
/// reused PID never mixes two processes (R46). Closed on drop.
pub struct ProcessQuery(OwnedHandle);

impl ProcessQuery {
    /// `None` when the process is gone or may not be queried.
    pub fn open(pid: Pid) -> Option<Self> {
        // The query-limited right only (R46).
        open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)
            .ok()
            .map(Self)
    }

    /// Creation time (Unix ms) while the process still runs; `None` once it has exited.
    pub fn started_ms(&self) -> Option<i64> {
        running_since(&self.0)
    }

    /// Win32 image path; `None` when it can't be read or is not valid UTF-16.
    pub fn image(&self) -> Option<String> {
        handle_image(&self.0).ok().flatten()
    }
}
