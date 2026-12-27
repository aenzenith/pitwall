//! The projects the app lists and how they are set up: projects added and made favourite, the
//! app's and each project's settings, the order dragged into place, and the folders of the
//! projects folder for the quick switcher.
//!
//! A project added to Pitwall stays in its list (`Settings::added`) until it is removed from it;
//! its star (`favorites.json`, shared with the VS Code extension) is a mark on top. Adding one
//! stars it too, but from the quick switcher (`add_unstarred`).

use super::*;

/// Every favourite among the added projects, so that taking its star off later, here or in a VS
/// Code window, leaves it in the list. Whether one was missing. Only where Pitwall reads the
/// favourites for itself (at its start, after its own writes): a heartbeat's read may be older
/// than a removal and would put the project back.
pub(super) fn keep_favourites(settings: &mut Settings, favourites: &[Favourite]) -> bool {
    let added = settings.added.get_or_insert_with(Vec::new);
    let before = added.len();
    for favourite in favourites {
        if !added.iter().any(|path| same_path(path, &favourite.path)) {
            added.push(favourite.path.clone());
        }
    }
    added.len() != before
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Folder {
    pub name: String,
    pub path: String,
}

impl Core {
    pub fn add_project(&self, path: &str) -> Result<(), String> {
        let dir = Path::new(path);

        if !dir.is_dir() {
            return Err(t!("core.error.notFolder", path = path));
        }

        self.registry.set_favourite(Favourite { path: path.to_string(), name: folder_name(path) }, true);
        self.reload_favourites();
        self.notify();
        Ok(())
    }

    /// A folder added from the quick switcher: one of Pitwall's projects, with no star.
    pub fn add_unstarred(&self, path: &str) -> Result<(), String> {
        if !Path::new(path).is_dir() {
            return Err(t!("core.error.notFolder", path = path));
        }

        let favourite = Favourite { path: path.to_string(), name: folder_name(path) };
        if keep_favourites(&mut self.lock().settings, std::slice::from_ref(&favourite)) {
            self.save_settings();
        }
        self.notify();
        Ok(())
    }

    /// A star put on or taken off. Either way the project is one of the added ones from then: the
    /// star taken off leaves it in the list (`remove_project` takes it out).
    pub fn set_favourite(&self, path: &str, on: bool) {
        let favourite = Favourite { path: path.to_string(), name: folder_name(path) };
        if keep_favourites(&mut self.lock().settings, std::slice::from_ref(&favourite)) {
            self.save_settings();
        }
        self.registry.set_favourite(favourite, on);
        self.reload_favourites();
        self.notify();
    }

    /// "Remove from Pitwall": the project is no added one and no favourite any more. A VS Code
    /// window that has it open, or a server of it that runs, still shows it, as for any project.
    pub fn remove_project(self: &Arc<Self>, path: &str) {
        self.registry.set_favourite(Favourite { path: path.to_string(), name: folder_name(path) }, false);
        self.reload_favourites();
        {
            let mut inner = self.lock();
            if let Some(added) = &mut inner.settings.added {
                added.retain(|known| !same_path(known, path));
            }
        }
        self.save_settings();
        self.notify();
        self.capture_let_go(path);
    }

    /// The favourites read again after a write of Pitwall's own, each kept among the added
    /// projects (`keep_favourites`).
    pub(super) fn reload_favourites(&self) {
        let favourites = self.registry.read_favourites();
        let grew = {
            let mut inner = self.lock();
            let grew = keep_favourites(&mut inner.settings, &favourites);
            inner.favourites = favourites;
            grew
        };
        if grew {
            self.save_settings();
        }
    }

    /// The Settings page's form takes hold. Project overrides, the list order, the shortcut
    /// keys, the projects folder, the board shown last, how it is drawn, the teams, what is told
    /// and when (the notifications, quiet, the muted projects), the team radio and what the core
    /// notes for itself (the version seen, the first run, the folders known) have their own
    /// commands: those stay as they are here, whatever the form holds of them, which may be
    /// older. Taken and put back under one lock, so nothing changes in between.
    pub fn set_settings_form(self: &Arc<Self>, form: Settings) {
        let language = form.language.clone();
        let unnamed = {
            let mut inner = self.lock();
            let kept = std::mem::take(&mut inner.settings);
            let unnamed = PackageManager::parse(&kept.package_manager).is_some() && PackageManager::parse(&form.package_manager).is_none();
            // Turned on: its first look only notes what is there (`discover.rs`).
            let seen_folders = if form.suggest_projects && !kept.suggest_projects { Vec::new() } else { kept.seen_folders };
            inner.settings = Settings {
                projects: kept.projects,
                order: kept.order,
                shortcut_keys: kept.shortcut_keys,
                // By its own commands too (`set_waiting_shortcut`).
                waiting_shortcut: kept.waiting_shortcut,
                waiting_shortcut_keys: kept.waiting_shortcut_keys,
                projects_dir: kept.projects_dir,
                board_scope: kept.board_scope,
                board_view: kept.board_view,
                files_preview: kept.files_preview,
                projects_column: kept.projects_column,
                favourites_only: kept.favourites_only,
                added: kept.added,
                teams: kept.teams,
                seen_version: kept.seen_version,
                update_told: kept.update_told,
                onboarded: kept.onboarded,
                seen_folders,
                // Noted by the core once (`Settings::upgraded`), never by the form.
                mail_sound_moved: kept.mail_sound_moved,
                // The sounds the user added: by their own commands (`custom_sounds.rs`).
                custom_sounds: kept.custom_sounds,
                // Settings › Notifications' own, each by its command (`signals.rs`).
                notify: kept.notify,
                notifications: kept.notifications,
                fuel_alert: kept.fuel_alert,
                radio: kept.radio,
                // The chequered flag's, the mini tower's and the command line's: each by its own commands.
                flag: kept.flag,
                tower: kept.tower,
                cli: kept.cli,
                // Where the terminal panel stands: by its own commands (`layout.rs`).
                terminal_place: kept.terminal_place,
                // Where the canvases' window was left: by its own window (`canvas.rs`).
                canvas_frame: kept.canvas_frame,
                // What its empty box opened last: by its own command (`set_terminal_start`).
                terminal_start: kept.terminal_start,
                // Claude's accounts: by their own commands (`core/accounts.rs`).
                accounts: kept.accounts,
                // The agents: by their own commands (`agents.rs`).
                agents: kept.agents,
                // The chat's: by its own command (`set_chat_settings`).
                chat: kept.chat,
                // The integrations' switches: by their own commands (`clickup.rs`).
                integrations: kept.integrations,
                // Delta's: by its own command (`assistant_set`).
                assistant: kept.assistant,
                // The phone app's door: by its own command (`phone_door_set`).
                phone_door: kept.phone_door,
                ..form
            };
            unnamed
        };

        self.save_settings();
        i18n::set(i18n::resolve(&language));
        self.retell_issues();
        self.notify();
        if unnamed {
            self.managers_unnamed();
        }
    }

    /// The settings as a whole, as a test sets a core up; the app changes them part by part.
    #[cfg(test)]
    pub fn set_settings(&self, settings: Settings) {
        i18n::set(i18n::resolve(&settings.language));
        self.lock().settings = settings;
        self.save_settings();
        self.notify();
    }

    pub fn settings(&self) -> Settings {
        self.lock().settings.clone()
    }

    /// Writes the settings as they are now. One writer at a time, and each takes what it writes
    /// once its turn has come: the file never ends up older than what the core holds.
    pub(super) fn save_settings(&self) {
        let _writing = self.settings_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let settings = self.lock().settings.clone();
        settings.save(&self.cfg.settings_file);
    }

    /// New keys for the quick switcher, which is on from then.
    pub fn set_shortcut_keys(&self, keys: String) {
        {
            let mut inner = self.lock();
            inner.settings.shortcut = true;
            inner.settings.shortcut_keys = keys;
        }

        self.save_settings();
        self.notify();
    }

    /// The switch of the shortcut that brings up what waits, and its keys when they are new.
    pub fn set_waiting_shortcut(&self, on: bool, keys: Option<String>) {
        {
            let mut inner = self.lock();
            inner.settings.waiting_shortcut = on;
            if let Some(keys) = keys {
                inner.settings.waiting_shortcut_keys = keys;
            }
        }
        self.save_settings();
        self.notify();
    }

    /// The quick switcher's shortcut is off: the desktop's portal was told no (`shortcuts/portal.rs`).
    #[cfg(target_os = "linux")]
    pub fn shortcut_off(&self) {
        self.lock().settings.shortcut = false;
        self.save_settings();
        self.notify();
    }

    /// The list order after a drag; paths not in it fall back to name order after it.
    pub fn reorder(&self, paths: Vec<String>) {
        {
            let mut inner = self.lock();
            inner.settings.order = merge_order(&inner.settings.order, paths);
        }

        self.save_settings();
        self.notify();
    }

    /// The board the Board page shows (`all`, or a project's path), kept for its next opening.
    pub fn set_board_scope(&self, scope: String) {
        {
            let mut inner = self.lock();
            if inner.settings.board_scope.as_deref() == Some(scope.as_str()) {
                return;
            }
            inner.settings.board_scope = Some(scope);
        }

        self.save_settings();
        self.notify();
    }

    /// How the Board page draws a project's board (`columns` or `list`), kept for its next opening.
    pub fn set_board_view(&self, view: String) {
        {
            let mut inner = self.lock();
            if inner.settings.board_view.as_deref() == Some(view.as_str()) {
                return;
            }
            inner.settings.board_view = Some(view);
        }

        self.save_settings();
        self.notify();
    }

    /// Whether the list shows only the favourites and the projects at work, kept until it is
    /// turned off.
    pub fn set_favourites_only(&self, on: bool) {
        {
            let mut inner = self.lock();
            if inner.settings.favourites_only == on {
                return;
            }
            inner.settings.favourites_only = on;
        }

        self.save_settings();
        self.notify();
    }

    /// Whether the Files window shows a Markdown or SVG file as its preview, kept until it is turned off.
    pub fn set_files_preview(&self, on: bool) {
        {
            let mut inner = self.lock();
            if inner.settings.files_preview == on {
                return;
            }
            inner.settings.files_preview = on;
        }

        self.save_settings();
        self.notify();
    }

    /// Whether the terminal panel's project column shows, kept as the user last left it.
    pub fn set_projects_column(&self, on: bool) {
        {
            let mut inner = self.lock();
            if inner.settings.projects_column == on {
                return;
            }
            inner.settings.projects_column = on;
        }

        self.save_settings();
        self.notify();
    }

    /// What the empty terminal panel's box opened (`shell`, `chat` or an agent's id,
    /// `settings::is_terminal_start`), picked again at its next start. Any other word changes
    /// nothing.
    pub fn set_terminal_start(&self, kind: &str) {
        if !crate::settings::is_terminal_start(kind) {
            return;
        }
        {
            let mut inner = self.lock();
            if inner.settings.terminal_start.as_deref() == Some(kind) {
                return;
            }
            inner.settings.terminal_start = Some(kind.to_string());
        }

        self.save_settings();
        self.notify();
    }

    /// Where the project at `path` runs (`ProjectSettings::work_dir`): its settings read under
    /// the lock, its folder looked at after it.
    pub fn work_dir(&self, path: &str) -> Option<PathBuf> {
        let project = self.lock().settings.project(path);
        project.work_dir(path)
    }

    pub fn set_project_settings(self: &Arc<Self>, path: &str, mut project: ProjectSettings) {
        let (moved, asks) = {
            let mut inner = self.lock();
            let on = |project: &ProjectSettings| project.capture.as_ref().is_some_and(|capture| capture.on);
            let asks = on(&inner.settings.project(path)) != on(&project);
            // Whether its chats were allowed is `chat_trust`'s alone: a form never takes it away.
            project.chat_trusted = inner.settings.project(path).chat_trusted;
            // Nor its mail rules, which are Posta's commands' alone (`core/mail/`).
            project.mail = inner.settings.project(path).mail;
            // Nor its Google Chat chats and what its agents may do there (`core/gchat/`).
            project.gchat = inner.settings.project(path).gchat;
            project.capture = project.capture.map(crate::settings::ProjectCapture::checked);
            // Nor what a newer Pitwall keeps there for its later agents (`agentStarts`): the form
            // says the known agents' parts alone.
            project.agent_starts = crate::agent::antigravity::merge_project_starts(project.agent_starts.as_ref(), inner.settings.project(path).agent_starts.as_ref());
            // Its lock file is looked for again where it runs now (`detect_managers`).
            let moved = inner.settings.project(path).folder != project.folder;
            if moved {
                inner.managers.remove(path);
            }
            if project == ProjectSettings::default() {
                inner.settings.projects.remove(path);
            } else {
                inner.settings.projects.insert(path.to_string(), project);
            }
            (moved, asks)
        };

        self.save_settings();
        if asks {
            // The radio's `page_shots` is told of only while some project asks for it.
            let _ = self.radio_publish();
        }
        self.notify();
        if moved {
            self.refresh_git(vec![path.to_string()]);
        }
    }

    /// This version's notes, in the language spoken.
    pub fn whats_new(&self) -> crate::whatsnew::WhatsNew {
        let inner = self.lock();
        crate::whatsnew::view(inner.whats_new, i18n::current())
    }

    /// The notes were shown: they don't come up by themselves again.
    pub fn whats_new_seen(&self) {
        let noted = {
            let mut inner = self.lock();
            inner.whats_new = false;
            let noted = inner.settings.seen_version.as_deref() != Some(crate::whatsnew::CURRENT);
            if noted {
                inner.settings.seen_version = Some(crate::whatsnew::CURRENT.to_string());
            }
            noted
        };

        if noted {
            self.save_settings();
        }
        self.notify();
    }

    /// Subfolders of the projects folder (see `Settings::projects_dir`), for the quick switcher's
    /// search when no project matches. Hidden folders and files are left out.
    pub fn project_folders(&self) -> Vec<Folder> {
        let Some(dir) = self.lock().settings.projects_dir.clone() else {
            return Vec::new();
        };
        let Ok(entries) = fs::read_dir(&dir) else {
            return Vec::new();
        };

        let mut folders: Vec<Folder> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = entry.path();
                (!name.starts_with('.') && path.is_dir()).then(|| Folder { name, path: path.to_string_lossy().into_owned() })
            })
            .take(5000)
            .collect();

        folders.sort_by_key(|folder| folder.name.to_lowercase());
        folders
    }

    /// The folder `path` names as the system spells it, when the terminal panel's project column
    /// may show it in Finder: a listed project's own folder, the projects folder (its own row), or
    /// a folder right inside it whose name doesn't start with a dot. Links and `..` are followed
    /// first, so neither takes it anywhere else. A file, a path that isn't there and a folder
    /// deeper in it are none.
    pub fn folder_to_show(&self, path: &str) -> Option<PathBuf> {
        let real = fs::canonicalize(path).ok().filter(|real| real.is_dir())?;
        if self.listed_paths().iter().any(|listed| fs::canonicalize(listed).is_ok_and(|own| own == real)) {
            return Some(real);
        }

        let dir = self.lock().settings.projects_dir.clone()?;
        let dir = fs::canonicalize(dir).ok()?;
        // The projects folder itself (its row in the column), or a folder right inside it.
        if real == dir {
            return Some(real);
        }
        let hidden = real.file_name().is_none_or(|name| name.to_string_lossy().starts_with('.'));
        (real.parent() == Some(dir.as_path()) && !hidden).then_some(real)
    }
}

/// The new order of the listed projects, keeping the place of projects that aren't listed right
/// now (a closed window that isn't a favourite): each stays right after the project it followed,
/// so it comes back where it was.
pub(super) fn merge_order(old: &[String], listed: Vec<String>) -> Vec<String> {
    let mut merged = listed;
    let mut anchor: Option<String> = None;

    for path in old {
        if merged.contains(path) {
            anchor = Some(path.clone());
            continue;
        }

        let at = anchor.as_ref().and_then(|a| merged.iter().position(|p| p == a)).map_or(0, |i| i + 1);
        merged.insert(at, path.clone());
        anchor = Some(path.clone());
    }

    merged
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// The window names the folder to show in Finder: only a listed project's own folder or a
    /// visible one right inside the projects folder is shown, whatever a link or `..` makes of
    /// the path, and nothing that isn't a folder.
    #[test]
    fn only_a_listed_project_or_a_folder_of_the_projects_folder_is_shown() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = root.join("projects");
        for folder in ["projects/paddock/src", "projects/.hidden", "outside", "elsewhere/garage"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        fs::write(dir.join("notes.txt"), "notes").unwrap();
        std::os::unix::fs::symlink(root.join("outside"), dir.join("shortcut")).unwrap();

        let core = Core::new(
            CoreConfig {
                registry_dir: root.join("registry"),
                claude_dir: root.join("claude"),
                codex_home: root.join("codex"),
                antigravity_home: root.join("antigravity"),
                settings_file: root.join("settings.json"),
                claude_settings: root.join("claude-settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        );
        core.set_projects_dir(Some(dir.to_string_lossy().into_owned()));
        let garage = root.join("elsewhere").join("garage");
        core.add_project(&garage.to_string_lossy()).unwrap();

        let real = |path: &Path| Some(fs::canonicalize(path).unwrap());
        for (path, shown) in [
            (dir.join("paddock"), real(&dir.join("paddock"))),
            (garage.clone(), real(&garage)),
            (dir.clone(), real(&dir)),
            (dir.join("paddock").join("src"), None),
            (dir.join("paddock/../../outside"), None),
            (dir.join("shortcut"), None),
            (dir.join(".hidden"), None),
            (dir.join("missing"), None),
            (dir.join("notes.txt"), None),
        ] {
            assert_eq!(core.folder_to_show(&path.to_string_lossy()), shown, "{path:?}");
        }
    }
}
