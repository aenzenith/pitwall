//! Port probes and reservations. Port of the extension's `src/ports.ts`.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// Ports handed out stay reserved this long: the server may not be listening yet.
const RESERVATION: Duration = Duration::from_secs(60);
const PROBE_TIMEOUT: Duration = Duration::from_millis(400);

/// Something listens on `host:port`.
pub fn is_port_in_use(port: u16, host: IpAddr) -> bool {
    TcpStream::connect_timeout(&SocketAddr::new(host, port), PROBE_TIMEOUT).is_ok()
}

/// Listening on IPv4 or IPv6 loopback. `localhost` resolves to `::1` only on some Node versions,
/// so one address alone would mislead the health probe.
pub fn is_port_served(port: u16) -> bool {
    is_port_in_use(port, IpAddr::V4(Ipv4Addr::LOCALHOST)) || is_port_in_use(port, IpAddr::V6(Ipv6Addr::LOCALHOST))
}

pub fn find_free_port(from: u16, tries: u16) -> Option<u16> {
    (from..from.saturating_add(tries)).find(|&port| port > 0 && !is_port_served(port))
}

/// The processes that listen on `port`, at any address of this computer: the ones the system tells
/// this user of (another user's, root's too, may be left out). None when it can't be asked.
#[cfg(target_os = "macos")]
pub fn listeners(port: u16) -> Option<Vec<u32>> {
    let port = format!("-iTCP:{port}");
    let mut lsof = crate::process::command("/usr/sbin/lsof");
    let said = crate::process::output_within(lsof.args(["-nP", &port, "-sTCP:LISTEN", "-t"]), Duration::from_secs(2)).ok()?;
    // It ends with an error when nobody does.
    Some(String::from_utf8_lossy(&said.stdout).lines().filter_map(|line| line.trim().parse().ok()).collect())
}

#[cfg(target_os = "linux")]
pub fn listeners(port: u16) -> Option<Vec<u32>> {
    use std::collections::HashSet;
    use std::fs;

    // `sl local_address rem_address st … inode`, each address `<hex>:<port in hex>`; `0A` listens.
    let sockets = |file: &str| {
        let table = fs::read_to_string(file).ok()?;
        let socket = |line: &str| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let (_, own) = fields.get(1)?.rsplit_once(':')?;
            let listens = *fields.get(3)? == "0A" && u16::from_str_radix(own, 16) == Ok(port);
            listens.then(|| fields.get(9).map(|inode| format!("socket:[{inode}]"))).flatten()
        };
        Some(table.lines().skip(1).filter_map(socket).collect::<HashSet<String>>())
    };
    let mut asked = sockets("/proc/net/tcp")?;
    asked.extend(sockets("/proc/net/tcp6").unwrap_or_default());
    if asked.is_empty() {
        return Some(Vec::new());
    }
    let holds = |pid: &u32| {
        let open = fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten();
        open.filter_map(|entry| fs::read_link(entry.path()).ok()).any(|to| asked.contains(&*to.to_string_lossy()))
    };
    let pids = fs::read_dir("/proc").ok()?.flatten().filter_map(|entry| entry.file_name().to_string_lossy().parse::<u32>().ok());
    Some(pids.filter(holds).collect())
}

#[cfg(windows)]
pub fn listeners(port: u16) -> Option<Vec<u32>> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER};
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};

    /// Each row of the table of `family`, a count and then the rows.
    fn rows<Row: Copy>(family: u16) -> Option<Vec<Row>> {
        let mut size = 16 * 1024u32;
        let mut table: Vec<u32> = Vec::new();
        // The table may grow between the two asks: a few tries at most.
        let read = (0..4).any(|_| {
            table = vec![0; (size as usize).div_ceil(4)];
            // SAFETY: `table` holds `size` bytes, aligned for the rows, which are all of `u32`s and bytes.
            unsafe { GetExtendedTcpTable(table.as_mut_ptr().cast(), &mut size, 0, u32::from(family), TCP_TABLE_OWNER_PID_LISTENER, 0) == 0 }
        });
        if !read {
            return None;
        }
        let count = (table[0] as usize).min((table.len() - 1) * 4 / size_of::<Row>());
        // SAFETY: `count` rows stand after the count, inside `table`.
        Some((0..count).map(|at| unsafe { table.as_ptr().add(1).cast::<Row>().add(at).read_unaligned() }).collect())
    }

    // The port stands in the low half, in network order.
    let own = |said: u32| u16::from_be(said as u16) == port;
    let mut pids: Vec<u32> = rows::<MIB_TCPROW_OWNER_PID>(AF_INET)?.into_iter().filter(|row| own(row.dwLocalPort)).map(|row| row.dwOwningPid).collect();
    pids.extend(rows::<MIB_TCP6ROW_OWNER_PID>(AF_INET6).unwrap_or_default().into_iter().filter(|row| own(row.dwLocalPort)).map(|row| row.dwOwningPid));
    Some(pids)
}

#[derive(Default)]
pub struct Reservations {
    /// Each port handed out: when, and to which project.
    handed_out: HashMap<u16, (Instant, String)>,
}

impl Reservations {
    /// The first port at or above `from` that nothing listens on and that wasn't just handed out
    /// to another project. `holder` (the project's folder) gets its own port again: a server
    /// restarted right after its start keeps its address.
    pub fn reserve_free(&mut self, from: u16, holder: &str) -> Option<u16> {
        self.handed_out.retain(|_, (at, _)| at.elapsed() < RESERVATION);

        let mut candidate = from;

        for _ in 0..40 {
            let free = find_free_port(candidate, 40)?;

            if self.handed_out.get(&free).is_none_or(|(_, held_by)| held_by == holder) {
                self.handed_out.insert(free, (Instant::now(), holder.to_string()));
                return Some(free);
            }

            candidate = free.checked_add(1)?;
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_busy_port_and_a_just_handed_out_port_are_both_skipped() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = listener.local_addr().unwrap().port();
        let mut reservations = Reservations::default();

        let first = reservations.reserve_free(busy, "/projects/one").unwrap();
        let second = reservations.reserve_free(busy, "/projects/two").unwrap();

        assert_ne!(first, busy);
        assert_ne!(second, busy);
        assert_ne!(first, second);
        // A restart right after the start: the project's own port, not the next one.
        assert_eq!(reservations.reserve_free(busy, "/projects/one"), Some(first));

        // Who listens there, and where: this very process.
        assert_eq!(listeners(busy), Some(vec![std::process::id()]));
        assert_eq!(crate::process::folder_of(std::process::id()), std::env::current_dir().ok());
    }
}
