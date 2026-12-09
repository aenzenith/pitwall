//! `pitwall-hold launch` (unix) and `pitwall-hold serve` (Windows): a holder, booted from its
//! stdin by Pitwall (CONTRACT.md §3).

// A panic in the terminal model is caught and the child kept: a holder that aborts on one loses
// the session it holds.
#[cfg(not(panic = "unwind"))]
compile_error!("pitwall-hold is built with panic = \"unwind\"");

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("launch") => pitwall_hold::launch::holder(pitwall_hold::launch::Mode::Launch),
        Some("serve") => pitwall_hold::launch::holder(pitwall_hold::launch::Mode::Serve),
        Some("--version") => println!("pitwall-hold {}", pitwall_hold::launch::BUILD),
        _ => std::process::exit(2),
    }
}
