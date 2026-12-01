//! How much memory a process and those under it hold, as the system's own monitor counts it: on
//! macOS each one's footprint (Activity Monitor's "Memory"), elsewhere its resident set. Asked
//! when the idle sessions of the terminal panel's tabs are weighed (`core/rest.rs`), never kept.

use std::collections::{HashMap, HashSet};

use crate::process::ProcessInfo;

/// `root` and every process under it in `table`, `root` first.
pub fn tree(table: &HashMap<u32, ProcessInfo>, root: u32) -> Vec<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&pid, process) in table {
        if process.parent != pid {
            children.entry(process.parent).or_default().push(pid);
        }
    }
    let mut seen: HashSet<u32> = HashSet::from([root]);
    let mut found = vec![root];
    let mut at = 0;
    while let Some(&pid) = found.get(at) {
        at += 1;
        for &child in children.get(&pid).into_iter().flatten() {
            if seen.insert(child) {
                found.push(child);
            }
        }
    }
    found
}

/// What `pids` hold together, in bytes; a process that can't be read counts nothing.
#[cfg(target_os = "macos")]
pub fn held(pids: &[u32]) -> u64 {
    pids.iter().filter_map(|&pid| footprint(pid)).sum()
}

/// A process's footprint: what Activity Monitor shows as its memory.
#[cfg(target_os = "macos")]
fn footprint(pid: u32) -> Option<u64> {
    let pid = libc::c_int::try_from(pid).ok()?;
    // SAFETY: plain integers and arrays of them; all zeros is a valid value.
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is the V4 structure the flavor names, and lives across the call.
    let read = unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, (&mut info as *mut libc::rusage_info_v4).cast()) };
    (read == 0).then_some(info.ri_phys_footprint)
}

/// What `pids` hold together, in bytes: their resident sets; a process that can't be read counts
/// nothing.
#[cfg(not(target_os = "macos"))]
pub fn held(pids: &[u32]) -> u64 {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

    let pids: Vec<Pid> = pids.iter().map(|&pid| Pid::from_u32(pid)).collect();
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), true, ProcessRefreshKind::nothing().with_memory());
    pids.iter().filter_map(|pid| system.process(*pid)).map(|process| process.memory()).sum()
}

