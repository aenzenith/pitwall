//! End to end: real `npm run dev` servers through the login shell, a fake VS Code window in the
//! shared registry, and the routing between them.

use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use super::projects::merge_order;
use crate::ports::is_port_served;
use crate::registry::{now_ms, ProjectState, RemoteCommand, WindowRecord};

const SERVER_JS: &str = r#"
const i = process.argv.indexOf('--port');
const port = i > 0 ? Number(process.argv[i + 1]) : Number(require('fs').readFileSync(__dirname + '/port.txt', 'utf8'));
require('http').createServer((q, s) => s.end('ok')).listen(port, '127.0.0.1', () => console.log(`  ➜  Local:   http://localhost:${port}/`));
"#;

const CRASH_JS: &str = "console.error(\"Error: Cannot find module 'vite'\"); process.exit(1);";

struct Fixture {
    _tmp: tempfile::TempDir,
    core: Arc<Core>,
    registry_dir: std::path::PathBuf,
    project: String,
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// `cargo test` puts on `PATH`, first, every folder a build script names for linking inside the
/// build folder, and whisper-rs-sys names each folder of whisper.cpp's cmake build: on Windows
/// that `PATH` (16 000 characters on CI) is longer than `cmd.exe` reads, and neither `npm` nor
/// `node` is found. The tests' servers run without those folders, as an installed app's do.
#[cfg(windows)]
fn drop_build_folders_from_path() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let (Some(build), Some(path)) = (cargo_build_folder(), std::env::var_os("PATH")) else { return };
        let kept: Vec<_> = std::env::split_paths(&path).filter(|folder| !within(folder, &build)).collect();
        std::env::set_var("PATH", std::env::join_paths(kept).unwrap());
    });
}

/// The folder cargo builds the packages' build scripts in: the nearest `build` above this
/// package's own `OUT_DIR` (`<target>\debug\build\pitwall-<hash>\out`, or
/// `…\build\pitwall/<hash>\out` in cargo's newer layout).
#[cfg(windows)]
fn cargo_build_folder() -> Option<std::path::PathBuf> {
    Path::new(env!("OUT_DIR")).ancestors().find(|folder| folder.file_name().is_some_and(|name| name.eq_ignore_ascii_case("build"))).map(Path::to_path_buf)
}

/// Whether `folder` is `outer` or inside it, whichever slashes and letter case either is written with.
#[cfg(windows)]
fn within(folder: &Path, outer: &Path) -> bool {
    let plain = |path: &Path| format!("{}\\", path.to_string_lossy().trim_start_matches(r"\\?\").replace('/', "\\").trim_end_matches('\\').to_lowercase());
    plain(folder).starts_with(&plain(outer))
}

fn fixture(script: &str, files: &[(&str, &str)]) -> Fixture {
    #[cfg(windows)]
    drop_build_folders_from_path();
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("paddock");
    let registry_dir = tmp.path().join("registry");

    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("package.json"), format!(r#"{{"name":"paddock","scripts":{{"dev":"{script}"}}}}"#)).unwrap();
    for (name, content) in files {
        fs::write(project.join(name), content).unwrap();
    }

    let core = Core::new(
        CoreConfig {
            registry_dir: registry_dir.clone(),
            claude_dir: tmp.path().join("claude"),
            codex_home: tmp.path().join("codex"),
            settings_file: tmp.path().join("settings.json"),
            claude_settings: tmp.path().join("claude-settings.json"),
            legacy_registries: Vec::new(),
            title: "Pitwall".into(),
        },
        Arc::new(|_| {}),
    );

    Fixture { project: project.to_string_lossy().into_owned(), core, registry_dir, _tmp: tmp }
}

/// What the test process's shell finds, for a server test that heard nothing of its server: on
/// Windows the size of the environment and of `PATH`, and `node --version` run through the core's
/// shell, a plain `cmd`, `where` and by name; elsewhere nothing.
#[cfg(windows)]
fn shell_probe() -> String {
    use std::process::{Command, Output, Stdio};

    let said = |out: std::io::Result<Output>| match out {
        Ok(out) => format!("{} out={:?} err={:?}", out.status, String::from_utf8_lossy(&out.stdout).trim(), String::from_utf8_lossy(&out.stderr).trim()),
        Err(error) => format!("error: {error}"),
    };
    let run = |program: &str, args: &[&str]| said(Command::new(program).args(args).stdin(Stdio::null()).output());
    let path = std::env::var_os("PATH").unwrap_or_default();
    let folders: Vec<_> = std::env::split_paths(&path).collect();
    let in_target = folders.iter().filter(|folder| folder.to_string_lossy().contains("\\target\\")).count();
    let vars: Vec<_> = std::env::vars_os().collect();
    let size: usize = vars.iter().map(|(name, value)| name.len() + value.len() + 2).sum();
    let names: Vec<_> = vars.iter().map(|(name, _)| name.to_string_lossy().into_owned()).collect();
    let dir = std::env::temp_dir();
    let core_shell = said(crate::process::spawn_shell("node --version", &dir.to_string_lossy()).and_then(|child| child.wait_with_output()));
    format!(
        "\nbuild folder: {:?}\nenvironment: {} variables, {size} chars: {names:?}\nPATH: {} chars, {} folders, {in_target} in a target folder; the first: {:?}\ncore shell: {core_shell}\ncmd: {}\nwhere: {}\nnode: {}",
        cargo_build_folder(),
        vars.len(),
        path.len(),
        folders.len(),
        &folders[..folders.len().min(8)],
        run("cmd.exe", &["/D", "/S", "/C", "node --version"]),
        run("where.exe", &["node"]),
        run("node", &["--version"]),
    )
}

#[cfg(not(windows))]
fn shell_probe() -> String {
    String::new()
}

fn view(core: &Core, path: &str) -> ProjectView {
    core.snapshot().projects.into_iter().find(|p| p.path == path).expect("project listed")
}

fn wait_for(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    done()
}

fn server_fixture() -> (Fixture, u16) {
    let port = free_port();
    let fx = fixture("node server.js", &[("server.js", SERVER_JS), ("port.txt", &port.to_string())]);

    fx.core.add_project(&fx.project).unwrap();
    fx.core.set_project_settings(&fx.project, ProjectSettings { port: Some(port), ..Default::default() });
    (fx, port)
}

fn fake_window(dir: &Path, id: &str, project: &str, running: bool, root: bool) {
    let record = WindowRecord {
        window_id: id.into(),
        title: "paddock — VS Code".into(),
        updated_at: now_ms(),
        projects: vec![ProjectState {
            folder_path: project.into(),
            name: "paddock".into(),
            running,
            port: running.then_some(5999),
            url: None,
            started_at: None,
            issue: None,
            output: None,
        }],
        roots: Some(if root { vec![project.into()] } else { vec![] }),
        features: None,
        terminals: None,
    };
    fs::write(dir.join("windows").join(format!("{id}.json")), serde_json::to_string(&record).unwrap()).unwrap();
}

fn commands_for(dir: &Path, id: &str) -> Vec<RemoteCommand> {
    fs::read_dir(dir.join("commands"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&format!("{id}__")))
        .map(|e| serde_json::from_str(&fs::read_to_string(e.path()).unwrap()).unwrap())
        .collect()
}

#[test]
fn a_drag_keeps_the_place_of_projects_that_are_not_listed_right_now() {
    let v = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();

    // `x` belongs after `b`; it isn't listed while its window is closed.
    assert_eq!(merge_order(&v(&["a", "b", "x", "c"]), v(&["c", "a", "b"])), v(&["c", "a", "b", "x"]));
    // Hidden ones at the top stay at the top, in their order.
    assert_eq!(merge_order(&v(&["x", "y", "a", "b"]), v(&["b", "a"])), v(&["x", "y", "b", "a"]));
    // Nothing hidden: the drag is the order.
    assert_eq!(merge_order(&v(&["a", "b"]), v(&["b", "a", "n"])), v(&["b", "a", "n"]));
}

/// The Settings page sends its whole form, as it got it some time ago. What has a command of its
/// own (a team, a project's commands, the list's order…) may have changed since: were the form's
/// copy written, that would be gone from the file without a word (a project muted meanwhile
/// heard of again, a quiet period over). Only the preferences the form is for are taken from it.
#[test]
fn a_settings_form_leaves_what_has_a_command_of_its_own() {
    let fx = fixture("node server.js", &[]);
    let core = &fx.core;

    let own = ProjectSettings { port: Some(4000), commands: vec![command("queue", "node worker.js", true, false)], ..Default::default() };
    core.set_project_settings(&fx.project, own);
    core.reorder(vec![fx.project.clone()]);
    core.set_shortcut_keys("Alt+Space".into());
    core.set_projects_dir(Some(fx.project.clone()));
    core.set_board_scope("all".into());
    core.set_board_view("list".into());
    core.team_create("Race", vec![fx.project.clone()]).unwrap();
    core.set_onboarded();
    core.dismiss_suggestion(&fx.project);
    // Settings › Notifications' own (`signals.rs`).
    core.mute_project(&fx.project, true);
    core.set_notification("claude", false).unwrap();
    core.set_notification("command", true).unwrap();
    core.set_notification("fuel", false).unwrap();
    core.set_quiet_option("questions", false).unwrap();
    core.set_quiet_hours(true, "23:00", "07:00").unwrap();
    core.quiet_start(QuietFor::Open);
    // The chequered flag's, the mini tower's and the command line's own (`flag.rs`, `tower.rs`,
    // `cli`): each away from what a form that never heard of it holds.
    core.set_flag_at_quit(false);
    core.set_tower_option("on", true).unwrap();
    core.set_tower_shortcut_keys("Ctrl+Alt+KeyJ".into());
    core.set_tower_place([300, 382, 248, 184]);
    core.cli_links(true);
    let held = core.settings();
    assert_eq!((held.flag.at_quit, held.tower.place, held.cli.links), (false, Some([300, 382, 248, 184]), true));
    assert_eq!((held.notify, held.fuel_alert, held.notifications.muted.len(), held.notifications.quiet.is_some()), (false, false, 1, true));

    // A form that knows none of it, but for the preferences it is for.
    core.set_settings_form(Settings { script: "serve".into(), ground: "plain".into(), ..Settings::default() });

    let expected = Settings { script: "serve".into(), ground: "plain".into(), ..held };
    assert_eq!(core.settings(), expected);
    assert_eq!(Settings::load(&fx._tmp.path().join("settings.json")), expected, "and the file");
}

#[test]
fn a_server_starts_and_stopping_frees_the_port_of_the_whole_tree() {
    let (fx, port) = server_fixture();

    fx.core.act(&fx.project, Action::Start, Origin::User);

    assert!(wait_for(Duration::from_secs(30), || view(&fx.core, &fx.project).url.is_some()), "server never printed its URL");
    assert!(is_port_served(port));

    let running = view(&fx.core, &fx.project);
    assert_eq!(running.status, "running");
    assert_eq!(running.port, Some(port));
    assert!(fx.core.output(&fx.project).iter().any(|line| line.contains("npm run dev")));

    // npm → sh → node: the node grandchild holds the port; only a process-group kill frees it.
    fx.core.stop(&fx.project);

    assert_eq!(view(&fx.core, &fx.project).status, "stopped");
    assert!(wait_for(Duration::from_secs(5), || !is_port_served(port)), "the server outlived stop");
}

#[test]
fn quitting_leaves_no_server_behind() {
    let (fx, port) = server_fixture();

    fx.core.start(&fx.project, false, Origin::User);
    assert!(wait_for(Duration::from_secs(30), || is_port_served(port)));

    fx.core.dispose();

    assert!(wait_for(Duration::from_secs(5), || !is_port_served(port)), "a server survived quit");
}

#[test]
fn a_crashing_server_is_restarted_three_times_then_given_up() {
    let fx = fixture("node crash.js", &[("crash.js", CRASH_JS)]);
    fx.core.add_project(&fx.project).unwrap();

    fx.core.start(&fx.project, false, Origin::User);

    let gave_up = wait_for(Duration::from_secs(40), || {
        view(&fx.core, &fx.project).issue.is_some_and(|issue| issue.text.contains("gave up after 3 restarts"))
    });

    assert!(gave_up, "never gave up: {:?}", view(&fx.core, &fx.project).issue);

    let issue = view(&fx.core, &fx.project).issue.unwrap();
    assert_eq!(issue.kind, "crashed");
    assert!(issue.text.contains("Cannot find module 'vite'"), "{}\noutput: {:?}{}", issue.text, fx.core.output(&fx.project), shell_probe());
    assert_eq!(view(&fx.core, &fx.project).status, "crashed");
    let output = fx.core.output(&fx.project);
    assert_eq!(output.iter().filter(|l| l.contains("process ended")).count(), 4, "every run of the series stays in the output");
    assert_eq!(output.iter().filter(|l| l.starts_with("\u{1e}ended\t") && l.ends_with("\tcrashed:1")).count(), 3, "each under how it ended: {output:?}");
}

/// Disposes the core whatever comes of a test, so none of its servers outlives it.
struct Quit(Arc<Core>);

impl Drop for Quit {
    fn drop(&mut self) {
        self.0.dispose();
    }
}

/// A dev server with a proxy (an Express app, webpack's): http-proxy-middleware names its target
/// first, the server then gives its own address as a bare URL, and only later on its own
/// `Local:` line. The backend behind the proxy is down.
const PROXY_JS: &str = r#"
const fs = require('fs');
const port = Number(fs.readFileSync(__dirname + '/port.txt', 'utf8'));
const backend = Number(fs.readFileSync(__dirname + '/backend.txt', 'utf8'));
console.log(`[HPM] Proxy created: /api  -> http://localhost:${backend}`);
require('http').createServer((q, s) => s.end('ok')).listen(port, '127.0.0.1', () => {
  console.log(`Server listening on http://localhost:${port}`);
  setTimeout(() => console.log(`  ➜  Local:   http://localhost:${port}/`), 1500);
});
"#;

#[test]
fn a_proxys_target_never_stands_for_the_server_nor_gets_it_restarted() {
    let port = free_port();
    let backend = free_port();
    let fx = fixture("node proxy.js", &[("proxy.js", PROXY_JS), ("port.txt", &port.to_string()), ("backend.txt", &backend.to_string())]);
    fx.core.add_project(&fx.project).unwrap();
    let _quit = Quit(Arc::clone(&fx.core));
    let run = |core: &Core| core.lock().runs.get(&fx.project).map(|run| run.id);

    fx.core.start(&fx.project, false, Origin::User);

    // Two bare URLs on two ports: which is the server's can't be told, so neither is probed.
    let bare = format!("Server listening on http://localhost:{port}");
    assert!(wait_for(Duration::from_secs(30), || fx.core.output(&fx.project).contains(&bare)), "the server never said where it listens");
    let first = run(&fx.core);
    fx.core.check_health();
    assert!(view(&fx.core, &fx.project).issue.is_none(), "the backend's port was probed for the server's");

    let own = format!("http://localhost:{port}/");
    assert!(
        wait_for(Duration::from_secs(10), || view(&fx.core, &fx.project).url.as_deref() == Some(own.as_str())),
        "its own Local: line never took the proxy target's place: {:?}",
        view(&fx.core, &fx.project).url
    );
    assert_eq!(view(&fx.core, &fx.project).port, Some(port));
    fx.core.check_health();
    assert!(view(&fx.core, &fx.project).issue.is_none());
    assert_eq!(run(&fx.core), first, "a healthy server was restarted");
}

/// A dev script that runs more than the server (`concurrently`, a worker, an API under nodemon):
/// before the server is up the API finds its own port busy, and once it is up a second copy finds
/// the server's port taken by the server.
const SIDE_JS: &str = r#"
const fs = require('fs');
const port = Number(fs.readFileSync(__dirname + '/port.txt', 'utf8'));
const api = Number(fs.readFileSync(__dirname + '/api.txt', 'utf8'));
console.log(`[api] Error: listen EADDRINUSE: address already in use 127.0.0.1:${api}`);
require('http').createServer((q, s) => s.end('ok')).listen(port, '127.0.0.1', () => {
  console.log(`  ➜  Local:   http://localhost:${port}/`);
  setTimeout(() => console.log(`[worker] Error: listen EADDRINUSE: address already in use 127.0.0.1:${port}`), 1000);
});
"#;

#[test]
fn a_busy_port_another_process_finds_never_moves_the_server() {
    let port = free_port();
    let api = free_port();
    let fx = fixture("node side.js", &[("side.js", SIDE_JS), ("port.txt", &port.to_string()), ("api.txt", &api.to_string())]);
    fx.core.add_project(&fx.project).unwrap();
    fx.core.set_project_settings(&fx.project, ProjectSettings { port: Some(port), ..Default::default() });
    let _quit = Quit(Arc::clone(&fx.core));
    let run = |core: &Core| core.lock().runs.get(&fx.project).map(|run| (run.id, run.command.clone()));

    fx.core.start(&fx.project, false, Origin::User);

    assert!(wait_for(Duration::from_secs(30), || fx.core.output(&fx.project).iter().any(|line| line.starts_with("[worker]"))), "the second copy never spoke");
    let first = run(&fx.core);
    assert!(!wait_for(Duration::from_secs(3), || run(&fx.core) != first), "the server was stopped and started again: {:?}", run(&fx.core));
    assert_eq!(first.map(|(_, command)| command).as_deref(), Some("npm run dev"), "the server was moved to another port");
    assert_eq!(view(&fx.core, &fx.project).url, Some(format!("http://localhost:{port}/")));
}

#[test]
fn a_script_name_the_shell_would_read_is_refused_and_nothing_runs() {
    // The project's package.json has the script, so only the name's own check stands in the way.
    let fx = fixture("node server.js", &[]);
    let script = "dev;touch pwned";
    fs::write(Path::new(&fx.project).join("package.json"), format!(r#"{{"name":"paddock","scripts":{{"{script}":"node server.js"}}}}"#)).unwrap();
    fx.core.add_project(&fx.project).unwrap();

    let mut settings = fx.core.settings();
    settings.script = script.into();
    fx.core.set_settings(settings);

    fx.core.start(&fx.project, false, Origin::User);

    let project = view(&fx.core, &fx.project);
    assert_eq!(project.status, "stopped");
    assert!(project.issue.unwrap().text.contains("will not run"));
    assert!(fx.core.output(&fx.project).is_empty());
    assert!(!Path::new(&fx.project).join("pwned").exists());
}

#[test]
fn a_server_running_in_vs_code_is_stopped_there_not_here() {
    let fx = fixture("node server.js", &[]);

    fake_window(&fx.registry_dir, "vscode1", &fx.project, true, true);
    fx.core.heartbeat();

    let project = view(&fx.core, &fx.project);
    assert_eq!(project.status, "running");
    assert_eq!(project.owner.as_ref().map(|o| o.id.as_str()), Some("vscode1"));

    fx.core.act_now(&fx.project, Action::Start, Origin::User);
    assert!(commands_for(&fx.registry_dir, "vscode1").is_empty(), "a running server is not started twice");

    fx.core.act_now(&fx.project, Action::Stop, Origin::User);
    let sent = commands_for(&fx.registry_dir, "vscode1");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].action, "stop");
    assert_eq!(sent[0].issued_by, fx.core.registry.id);
}

#[test]
fn a_project_open_in_vs_code_is_started_by_that_window() {
    let fx = fixture("node server.js", &[]);

    fake_window(&fx.registry_dir, "vscode2", &fx.project, false, true);
    fx.core.heartbeat();
    assert_eq!(view(&fx.core, &fx.project).open_in.as_deref(), Some("paddock — VS Code"));

    fx.core.act_now(&fx.project, Action::Start, Origin::User);

    let sent = commands_for(&fx.registry_dir, "vscode2");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].action, "start");
    assert!(fx.core.output(&fx.project).is_empty(), "the app must not run it itself");
}

#[test]
fn a_start_command_from_vs_code_runs_the_server_here_and_is_published() {
    let (fx, port) = server_fixture();
    let vscode = Registry::with_id(fx.registry_dir.clone(), "VS Code", "vscode3");

    vscode.send(&fx.core.registry.id, "start", &fx.project);
    fx.core.tick(1);

    assert!(wait_for(Duration::from_secs(30), || is_port_served(port)));
    assert!(wait_for(Duration::from_secs(10), || view(&fx.core, &fx.project).url.is_some()));

    // The extension sees it as ours: running, with its port.
    fx.core.heartbeat();
    let ours = vscode.read_peers().into_iter().find(|r| r.window_id == fx.core.registry.id).expect("app published");
    let published = ours.owned().find(|p| p.folder_path == fx.project).expect("server published");
    assert!(published.running);
    assert_eq!(published.port, Some(port));

    fx.core.stop(&fx.project);
    assert!(wait_for(Duration::from_secs(5), || !is_port_served(port)));
}

fn command(id: &str, cmd: &str, keep_running: bool, with_server: bool) -> crate::settings::CustomCommand {
    crate::settings::CustomCommand {
        id: id.into(),
        name: id.into(),
        command: cmd.into(),
        keep_running,
        confirm: false,
        with_server,
    }
}

fn command_view(core: &Core, path: &str, id: &str) -> CommandView {
    view(core, path).commands.into_iter().find(|c| c.id == id).expect("command listed")
}

#[test]
fn custom_commands_run_stop_with_their_tree_and_record_results() {
    let worker_port = free_port();
    let fx = fixture(
        "node server.js",
        &[("server.js", SERVER_JS), ("port.txt", &free_port().to_string()), ("worker.js", &SERVER_JS.replace("port.txt", "worker-port.txt")), ("worker-port.txt", &worker_port.to_string())],
    );
    fx.core.add_project(&fx.project).unwrap();
    fx.core.set_project_settings(
        &fx.project,
        ProjectSettings {
            commands: vec![
                command("worker", "node worker.js", true, false),
                command("fail", "node -e \"process.exit(3)\"", false, false),
            ],
            ..Default::default()
        },
    );

    // A worker: its grandchild holds a port until the whole tree is stopped.
    fx.core.run_command(&fx.project, "worker");
    assert!(wait_for(Duration::from_secs(30), || is_port_served(worker_port)), "worker never listened");
    assert_eq!(command_view(&fx.core, &fx.project, "worker").status, "running");

    fx.core.stop_command(&fx.project, "worker");
    assert!(wait_for(Duration::from_secs(5), || !is_port_served(worker_port)), "the worker outlived stop");
    let stopped = command_view(&fx.core, &fx.project, "worker");
    assert_eq!(stopped.status, "idle");
    assert!(stopped.result.is_some_and(|r| r.stopped));

    // A one-off that fails: the exit code is kept.
    fx.core.run_command(&fx.project, "fail");
    assert!(wait_for(Duration::from_secs(20), || command_view(&fx.core, &fx.project, "fail").status == "failed"));
    assert_eq!(command_view(&fx.core, &fx.project, "fail").result.and_then(|r| r.code), Some(3));
}

#[test]
fn a_companion_command_starts_and_stops_with_the_dev_server() {
    let (fx, port) = server_fixture();
    let worker_port = free_port();
    fs::write(Path::new(&fx.project).join("worker.js"), SERVER_JS.replace("port.txt", "worker-port.txt")).unwrap();
    fs::write(Path::new(&fx.project).join("worker-port.txt"), worker_port.to_string()).unwrap();

    let mut settings = view(&fx.core, &fx.project).settings;
    settings.commands = vec![command("queue", "node worker.js", true, true)];
    fx.core.set_project_settings(&fx.project, settings);

    fx.core.start(&fx.project, false, Origin::User);
    assert!(wait_for(Duration::from_secs(30), || is_port_served(port) && is_port_served(worker_port)), "server and companion both up");

    fx.core.stop(&fx.project);
    assert!(wait_for(Duration::from_secs(5), || !is_port_served(port) && !is_port_served(worker_port)), "both down with the server");
}

#[test]
fn starting_deletes_only_day_files_older_than_kept() {
    let fx = fixture("node server.js", &[]);
    let dir = fx._tmp.path().join("activity");
    fs::create_dir_all(&dir).unwrap();
    for name in ["2020-01-01.jsonl", "2999-01-01.jsonl", "notes.txt", "2020-01-01.json"] {
        fs::write(dir.join(name), "{}\n").unwrap();
    }

    fx.core.record_app("start");

    assert!(!dir.join("2020-01-01.jsonl").exists());
    for kept in ["2999-01-01.jsonl", "notes.txt", "2020-01-01.json"] {
        assert!(dir.join(kept).exists(), "{kept} kept");
    }
}

/// A process in a group of its own, like a server another participant started.
#[cfg(unix)]
fn group_leader() -> std::process::Child {
    use std::os::unix::process::CommandExt;
    std::process::Command::new("sleep").arg("60").process_group(0).spawn().unwrap()
}

#[cfg(unix)]
fn pid_file(dir: &Path, window_id: &str, pid: u32) {
    let record = serde_json::json!({ "windowId": window_id, "entries": [{ "path": "/p", "pid": pid }] });
    fs::write(dir.join("pids").join(format!("{window_id}.json")), record.to_string()).unwrap();
}

#[test]
#[cfg(unix)]
fn only_a_participant_that_is_really_gone_has_its_servers_reaped() {
    let fx = fixture("node server.js", &[]);
    let stale = now_ms() - 120_000;

    // Asleep (or its extension host blocked): the record is old, its process still runs.
    let asleep = format!("{}-asleep", crate::registry::base36(std::process::id() as u64));
    // Gone: its process has exited.
    let mut exited = std::process::Command::new("true").spawn().unwrap();
    exited.wait().unwrap();
    let gone = format!("{}-gone", crate::registry::base36(exited.id() as u64));

    let mut kept = group_leader();
    let mut reaped = group_leader();
    for (id, child) in [(&asleep, &kept), (&gone, &reaped)] {
        let record = WindowRecord { window_id: id.clone(), title: id.clone(), updated_at: stale, projects: vec![], roots: None, features: None, terminals: None };
        fs::write(fx.registry_dir.join("windows").join(format!("{id}.json")), serde_json::to_string(&record).unwrap()).unwrap();
        pid_file(&fx.registry_dir, id, child.id());
    }

    assert_eq!(fx.core.reap_orphans(), 1);

    assert!(wait_for(Duration::from_secs(5), || reaped.try_wait().unwrap().is_some()), "a dead participant's server outlived the reaper");
    std::thread::sleep(Duration::from_millis(800));
    assert!(kept.try_wait().unwrap().is_none(), "a live participant's server was killed");
    assert!(fx.registry_dir.join("pids").join(format!("{asleep}.json")).exists());

    let _ = kept.kill();
    let _ = kept.wait();
}

#[test]
#[cfg(unix)]
fn stopping_a_command_ends_children_that_ignore_sigterm() {
    let fx = fixture("node server.js", &[]);
    fx.core.add_project(&fx.project).unwrap();
    // The shell goes on SIGTERM; the child it leaves behind ignores it.
    let stubborn = r#"sh -c 'trap "" TERM; echo ready; sleep 60' & wait"#;
    fx.core.set_project_settings(&fx.project, ProjectSettings { commands: vec![command("stubborn", stubborn, false, false)], ..Default::default() });

    fx.core.run_command(&fx.project, "stubborn");
    assert!(wait_for(Duration::from_secs(20), || fx.core.command_output(&fx.project, "stubborn").iter().any(|l| l == "ready")), "never started");
    let group = fx.core.lock().jobs.get(&job_key(&fx.project, "stubborn")).map(|job| job.pid()).expect("running");

    fx.core.stop_command(&fx.project, "stubborn");

    assert!(!process::group_alive(group), "something of the command outlived stop");
    assert_eq!(command_view(&fx.core, &fx.project, "stubborn").status, "idle");
}

#[test]
fn two_starts_at_once_run_one_server() {
    const COUNTING_JS: &str = "require('fs').appendFileSync(__dirname + '/starts.txt', process.pid + '\\n');\n";
    let port = free_port();
    let fx = fixture("node server.js", &[("server.js", &format!("{COUNTING_JS}{SERVER_JS}")), ("port.txt", &port.to_string())]);
    fx.core.add_project(&fx.project).unwrap();
    fx.core.set_project_settings(&fx.project, ProjectSettings { port: Some(port), ..Default::default() });

    let barrier = Arc::new(std::sync::Barrier::new(2));
    let starters: Vec<_> = (0..2)
        .map(|_| {
            let (core, project, barrier) = (Arc::clone(&fx.core), fx.project.clone(), Arc::clone(&barrier));
            std::thread::spawn(move || {
                barrier.wait();
                core.start(&project, false, Origin::User);
            })
        })
        .collect();
    for starter in starters {
        starter.join().unwrap();
    }

    assert!(wait_for(Duration::from_secs(30), || view(&fx.core, &fx.project).url.is_some()), "server never printed its URL");
    // Time enough for a second server to come up too, if one was started.
    std::thread::sleep(Duration::from_secs(3));

    let starts = fs::read_to_string(Path::new(&fx.project).join("starts.txt")).unwrap();
    assert_eq!(starts.lines().count(), 1, "servers started: {starts}");

    fx.core.stop(&fx.project);
}

#[test]
fn a_past_days_tokens_come_from_its_file_split_by_project() {
    use crate::spend::{SessionSpend, TokenTotals};

    let fx = fixture("node server.js", &[]);
    fx.core.add_project(&fx.project).unwrap();
    let dir = fx._tmp.path().join("activity");
    fs::create_dir_all(&dir).unwrap();

    let day = 24 * 60 * 60 * 1000;
    let yesterday = crate::clock::day_name(now_ms() - day);
    let before = crate::clock::day_name(now_ms() - 2 * day);
    let (start, end) = activity::day_bounds(&yesterday).unwrap();
    let (earlier, _) = activity::day_bounds(&before).unwrap();

    // Written by a version without tokens: the day shows as it did, with none. The path goes in as
    // JSON writes it: a Windows path's backslashes, put in bare, would make the lines unreadable.
    let path = serde_json::to_string(&fx.project).unwrap();
    let claude = |t: u64, state: &str| format!(r#"{{"t":{t},"path":{path},"kind":"claude","state":"{state}","session":"s1"}}"#);
    fs::write(dir.join(format!("{before}.jsonl")), format!("{}\n{}\n", claude(earlier + 3_600_000, "working"), claude(earlier + 7_200_000, "idle"))).unwrap();
    fs::write(dir.join(format!("{yesterday}.jsonl")), format!("{}\n{}\n", claude(start + 3_600_000, "working"), claude(start + 7_200_000, "idle"))).unwrap();

    let old = fx.core.day_summary(Some(&before));
    assert_eq!(old.spend, None);
    assert_eq!(old.projects.len(), 1);
    assert_eq!(old.projects[0].spend, None);

    let session = |total: u64, cost: f64, folder: &str| SessionSpend {
        tokens: TokenTotals { input: 0, output: total, cache_write: 0, cache_read: 0, total },
        cost_usd: cost,
        priced: true,
        models: vec!["claude-opus-5-5".into()],
        folder: folder.into(),
    };
    let sessions = HashMap::from([
        // Its project from the day's file.
        ("s1".to_string(), session(2_000_000, 2.0, "elsewhere")),
        // From the folder its logs are in.
        ("s2".to_string(), session(1_000_000, 1.0, &crate::claude::encode_project_path(&fx.project))),
        // Neither: a project not listed.
        ("s3".to_string(), session(1_000_000, 3.0, "-somewhere-else")),
    ]);
    fx.core.day_fuel(DayFuel { date: yesterday.clone(), tokens: 4_000_000, week: Some(6.0), estimated: false, used: Some(40.0), sessions });

    // The week as read through the day, for a restart to go on from.
    let first = WeekMark { t: start + 3_600_000, used: 30.0, before: None, resets: Some(1_000) };
    let refill = WeekMark { t: start + 5_400_000, used: 1.0, before: Some(38.0), resets: Some(1_000 + 7 * day as i64) };
    fx.core.record_week(&first);
    fx.core.record_week(&refill);
    assert_eq!(fx.core.week_marks(&yesterday), (vec![first, refill], Some(40.0)));

    let past = fx.core.day_summary(Some(&yesterday));
    // Its count through the day: the one written down, at the day's last moment it could be.
    assert_eq!(past.spend, Some(DaySpend { tokens: 4_000_000, week: Some(6.0), estimated: false, samples: vec![(end - 1, 4_000_000)] }));
    let project = past.projects.iter().find(|p| p.path == fx.project).expect("listed project");
    assert_eq!(project.spend, Some(ProjectSpend { tokens: 3_000_000, week: Some(3.0), cost: Some(3.0) }));
    assert!(past.projects.iter().all(|p| !p.path.is_empty()), "the projects not listed are in the total alone");
}

/// Pitwall keeps its own list of the projects added to it, made at the first start that has it
/// from what the settings knew (the order, the teams; a folder that is gone and the projects
/// folder itself are none) and the favourites. Taking a star off leaves a project in it and
/// "Remove from Pitwall" takes it out, for good: were the list made again at the next start, a
/// removed project would come back, and an unstarred one would vanish with no word.
#[test]
fn an_added_project_stays_listed_without_its_star_until_it_is_removed() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = |name: &str| {
        let path = tmp.path().join(name);
        fs::create_dir_all(&path).unwrap();
        path.to_string_lossy().into_owned()
    };
    let (garage, paddock, pit_lane) = (folder("garage"), folder("paddock"), folder("pit-lane"));
    let gone = tmp.path().join("gone").to_string_lossy().into_owned();
    let projects_dir = tmp.path().to_string_lossy().into_owned();
    let config = || CoreConfig {
        registry_dir: tmp.path().join("registry"),
        claude_dir: tmp.path().join("claude"),
        codex_home: tmp.path().join("codex"),
        settings_file: tmp.path().join("settings.json"),
        claude_settings: tmp.path().join("claude-settings.json"),
        legacy_registries: Vec::new(),
        title: "Pitwall".into(),
    };
    // An older version's settings, and a project starred in a VS Code window.
    let older = serde_json::json!({ "order": [paddock, gone, projects_dir], "projectsDir": projects_dir, "teams": [{ "id": "t", "name": "T", "projects": [garage] }] });
    fs::write(config().settings_file, older.to_string()).unwrap();
    Registry::new(config().registry_dir, "Code").set_favourite(Favourite { path: pit_lane.clone(), name: "pit-lane".into() }, true);
    let listed = |core: &Core| {
        let mut paths: Vec<String> = core.snapshot().projects.into_iter().map(|project| project.path).collect();
        paths.sort();
        paths
    };

    let core = Core::new(config(), Arc::new(|_| {}));
    assert_eq!(listed(&core), [garage.clone(), paddock.clone(), pit_lane.clone()]);

    core.set_favourite(&pit_lane, false);
    core.remove_project(&paddock);
    // Added from the quick switcher: listed, with no star.
    let pits = folder("pits");
    core.add_unstarred(&pits).unwrap();
    assert!(view(&core, &pits).added && !view(&core, &pits).favourite);
    core.remove_project(&pits);
    let unstarred = view(&core, &pit_lane);
    assert!(unstarred.added && !unstarred.favourite);
    assert_eq!(listed(&core), [garage.clone(), pit_lane.clone()]);

    drop(core);
    let core = Core::new(config(), Arc::new(|_| {}));
    assert_eq!(listed(&core), [garage, pit_lane], "the list is made once");
}

/// A project with Claude's logs and an empty seen book, for the looks at one session: the core,
/// the project's path, its log folder, and the watch's folder and the registry, as the next start
/// reads them.
struct Paddock {
    _tmp: tempfile::TempDir,
    core: Arc<Core>,
    path: String,
    logs: std::path::PathBuf,
    claude: std::path::PathBuf,
    registry: std::path::PathBuf,
}

impl Paddock {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let (claude, registry) = (tmp.path().join("claude").join("projects"), tmp.path().join("registry"));
        let project = tmp.path().join("paddock");
        fs::create_dir_all(&project).unwrap();
        let path = project.to_string_lossy().into_owned();
        let logs = claude.join(crate::claude::encode_project_path(&path));
        fs::create_dir_all(&logs).unwrap();
        fs::create_dir_all(&registry).unwrap();
        fs::write(registry.join("claude-seen.json"), r#"{"since":0,"paths":{}}"#).unwrap();
        let core = Core::new(
            CoreConfig {
                registry_dir: registry.clone(),
                claude_dir: claude.clone(),
                codex_home: tmp.path().join("codex"),
                settings_file: tmp.path().join("config").join("settings.json"),
                claude_settings: tmp.path().join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        );
        core.add_project(&path).unwrap();
        Self { _tmp: tmp, core, path, logs, claude, registry }
    }

    /// Session `id`'s log: one turn that finished at `at`.
    fn finished(&self, id: &str, at: &str) {
        let line = serde_json::json!({"type": "assistant", "timestamp": at, "cwd": self.path, "message": {"stop_reason": "end_turn", "content": [{"type": "text", "text": "Done."}]}});
        fs::write(self.logs.join(format!("{id}.jsonl")), format!("{line}\n")).unwrap();
    }

    /// The logs read as the watch reads them, and where Claude stands worked out.
    fn read(&self) {
        self.core.poll_files();
        self.core.follow_agents();
        self.core.refresh_claude();
    }

    fn waiting(&self) -> Vec<String> {
        let inner = self.core.lock();
        let mut ids: Vec<String> = inner.claude_sessions.get(&self.path).into_iter().flatten().filter(|session| session.phase == SessionPhase::Waiting).map(|session| session.id.clone()).collect();
        ids.sort();
        ids
    }

    /// As the next start finds them, from the seen book on disk.
    fn waiting_after_a_restart(&self) -> Vec<String> {
        let mut ids: Vec<String> = ClaudeWatch::new(self.claude.clone(), &self.registry).scan(std::slice::from_ref(&self.path)).sessions.into_iter().filter(|session| session.phase == SessionPhase::Waiting).map(|session| session.id).collect();
        ids.sort();
        ids
    }
}

const SESSION_A: &str = "6f1c2a4e-1b2c-4d3e-8f90-1234567890aa";
const SESSION_B: &str = "6f1c2a4e-1b2c-4d3e-8f90-1234567890bb";

/// Bringing one session up looks at that session alone (`reveal_claude` looks at it as
/// `mark_session_seen` does, before it brings it up): another session of the project that waits
/// with a finished turn keeps its dot, after a restart too, since the seen book is written only
/// up to that turn. Once nothing else waits there, the look is written past the turn, as a look
/// at the whole project is.
#[test]
fn a_session_looked_at_leaves_the_projects_other_sessions_waiting() {
    let (a, b) = (SESSION_A, SESSION_B);
    let paddock = Paddock::new();
    paddock.finished(a, "2026-09-24T17:33:00.000Z");
    paddock.finished(b, "2026-09-24T17:34:00.000Z");
    paddock.read();
    assert_eq!(paddock.waiting(), [a, b]);

    paddock.core.mark_session_seen(a);
    assert_eq!(paddock.waiting(), [b], "the other session keeps its dot");
    assert_eq!(paddock.waiting_after_a_restart(), [b], "and so after a restart, the look at the first one kept");

    paddock.core.mark_session_seen(b);
    assert_eq!(paddock.waiting(), [] as [&str; 0]);
    assert_eq!(paddock.waiting_after_a_restart(), [] as [&str; 0], "nothing else waits: the look is written down");
}

/// A session's turn that ended just before another session was looked at, while the watch hadn't
/// read it yet (it hears of a file's change a moment late), still waits once it is read: one
/// session looked at writes the seen book no further than that session's own finished turn.
#[test]
fn a_session_looked_at_never_hides_a_turn_the_scan_has_not_read_yet() {
    let (a, b) = (SESSION_A, SESSION_B);
    let paddock = Paddock::new();
    paddock.finished(a, "2026-09-24T17:33:00.000Z");
    paddock.read();
    assert_eq!(paddock.waiting(), [a]);

    // The other session finishes a moment before the look; its log isn't read yet.
    let ended = chrono::Utc::now() - chrono::Duration::milliseconds(300);
    paddock.finished(b, &ended.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    paddock.core.mark_session_seen(a);

    paddock.read();
    assert_eq!(paddock.waiting(), [b], "the turn the look never saw still waits");
    assert_eq!(paddock.waiting_after_a_restart(), [b], "and so after a restart");
}
