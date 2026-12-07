//! Opening things for the user: a project's address in the browser (a tab that already shows it
//! comes forward), a project's links, and the project's editor window.

use std::process::Stdio;

use super::*;
use crate::resolve::{herd_fallback_url, parse_app_url};

impl Core {
    /// Setting > `APP_URL` in `.env` > `<folder>.test` for Laravel > the server's own address.
    /// A `.env` that isn't a plain file (a secrets manager's pipe) is passed over. A server whose
    /// own command line takes the port Pitwall gives it (`{port}`) is reached where it said it
    /// listens, before `APP_URL` and Herd's address: those name another server.
    pub fn resolve_url(&self, path: &str, local: Option<String>) -> Option<String> {
        let (configured, own_port) = {
            let inner = self.lock();
            let configured = inner.settings.project(path).url.filter(|u| !u.trim().is_empty());
            (configured, inner.settings.server_command(path).is_some_and(|line| crate::resolve::has_port_slot(&line)))
        };

        if configured.is_some() {
            return configured;
        }
        if own_port && local.is_some() {
            return local;
        }

        // From the folder it runs in.
        if let Some(dir) = self.work_dir(path) {
            let env = crate::files::read_regular_string(&dir.join(".env"), crate::files::ENV_BYTES);
            if let Some(app_url) = env.as_deref().and_then(parse_app_url) {
                return Some(app_url);
            }

            if dir.join("artisan").exists() {
                return Some(herd_fallback_url(&folder_name(path)));
            }
        }

        local
    }

    /// Opens one of a project's links: the tab that already shows it comes forward, else it opens.
    /// Off the calling thread, as asking the browsers can take a moment. Only web and mail
    /// addresses open (see `links::normalize`); anything else is an error.
    pub fn open_url(self: &Arc<Self>, url: &str) -> Result<(), String> {
        if url.trim().is_empty() {
            return Ok(());
        }
        let url = crate::links::normalize(url).ok_or_else(|| t!("core.error.linkScheme", url = url.trim()))?;
        let core = Arc::clone(self);

        thread::spawn(move || {
            if !crate::browser::focus_page(&url) {
                core.emit(CoreEvent::Open(url));
            }
        });
        Ok(())
    }

    pub fn open_browser(self: &Arc<Self>, path: &str) {
        let local = self.snapshot().projects.into_iter().find(|p| p.path == path).and_then(|p| p.url);
        self.show_in_browser(path, local, false);
    }

    /// Shows the project in the browser: a tab that already has it (its address or the dev
    /// server's) comes forward, reloaded with `reload`; without one, the address opens. Off the
    /// calling thread, as asking the browsers can take a moment. Only a web address opens, so a
    /// project's setting or `.env` can't open a local file or app.
    pub(super) fn show_in_browser(self: &Arc<Self>, path: &str, local: Option<String>, reload: bool) {
        let Some(url) = self.resolve_url(path, local.clone()).and_then(|url| crate::links::normalize(&url)) else {
            return;
        };
        let urls: Vec<String> = std::iter::once(url.clone()).chain(local.filter(|l| *l != url)).collect();
        let core = Arc::clone(self);

        thread::spawn(move || {
            if !crate::browser::focus_tab(&urls, reload) {
                core.emit(CoreEvent::Open(url));
            }
        });
    }

    /// Opening the project's window is looking at it: its Claude turn counts as seen.
    pub fn open_editor(&self, path: &str) {
        self.launch_editor(path);
        self.mark_seen(path);
    }

    /// A project opened from outside the window with no session of it to bring up where it runs
    /// (a click on a notification, on the popover's or the switcher's project; `reveal.rs`): as
    /// Settings › Projects says for outside the window, as the tray's menu opens it
    /// (`Settings::open_outside`), Pitwall's window on its terminal, its Files window or its row,
    /// or its editor. The projects folder, a place of the terminals' own (`root.rs`), opens on its
    /// terminals unless that choice is the editor; a folder that is neither has only its editor.
    /// `true` when it went to the editor.
    pub(super) fn open_outside(&self, path: &str) -> bool {
        let listed = self.listed_paths();
        let place = {
            let inner = self.lock();
            match listed.iter().find(|listed| same_path(listed, path)) {
                Some(project) => Some((project.clone(), inner.settings.open_outside(project))),
                None => super::root::root_of(&inner, &listed)
                    .filter(|root| same_path(root, path) && Path::new(root).is_dir())
                    .map(|root| {
                        let target = if inner.settings.open_outside(&root) == "editor" { "editor" } else { "terminal" };
                        (root, target)
                    }),
            }
        };
        match place {
            Some((path, target)) if target != "editor" => {
                self.emit(CoreEvent::OpenOutside { path, target });
                false
            }
            _ => {
                self.launch_editor(path);
                true
            }
        }
    }

    /// Brings the project's editor window to the front, or opens the folder in a new window.
    pub(super) fn launch_editor(&self, path: &str) {
        let settings = self.lock().settings.clone();

        // `open -a <Editor> <folder>` focuses the window that has the folder open and opens a
        // new one otherwise. The URL scheme below is the fallback.
        #[cfg(target_os = "macos")]
        {
            let opened = process::command("open")
                .args(["-a", settings.editor_app(), path])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success());

            if opened {
                return;
            }
        }

        // Elsewhere the editor's own launcher (`code <folder>`, a `.cmd` on Windows) does the
        // same. Off the calling thread once started; without it, the URL scheme below.
        #[cfg(not(target_os = "macos"))]
        {
            let cli = editor_cli(settings.editor_scheme());
            let started = process::find_program(cli).and_then(|program| {
                process::command(program).arg(path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()
            });

            match started {
                Some(mut child) => {
                    thread::spawn(move || child.wait());
                    return;
                }
                None => eprintln!("pitwall: `{cli}` is not on PATH; opening the folder through the editor's URL scheme"),
            }
        }

        let scheme = settings.editor_scheme().to_string();
        let mut url_path = path.replace('\\', "/");

        if !url_path.starts_with('/') {
            url_path = format!("/{url_path}");
        }

        self.emit(CoreEvent::Open(format!("{scheme}://file{url_path}")));
    }
}

/// The command-line launcher of the editor that has URL scheme `scheme`.
#[cfg(not(target_os = "macos"))]
fn editor_cli(scheme: &str) -> &str {
    match scheme {
        "vscode" => "code",
        "vscode-insiders" => "code-insiders",
        other => other,
    }
}
