//! The projects folder (`Settings::projects_dir`) as a place of the terminals' own: no project,
//! so no server, commands, board, Git line or team, but tabs of every kind, the sessions of
//! Claude and Codex that run in that very folder (not in a folder under it: `claude::holds`),
//! whose waits and ends are told as a project's are, and the laps' jobs that run there (a
//! folder's jobs, `laps/`). The terminal panel's project column lists it last.

use super::*;
use super::snapshot::ProjectView;

/// The projects folder in the snapshot (`Snapshot::root`): a project's view of it, with no server,
/// commands or Git line, and whether the folder is there.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RootView {
    #[serde(flatten)]
    pub view: ProjectView,
    /// The folder isn't there (moved or deleted): nothing opens in it, and its agents aren't followed.
    pub missing: bool,
}

/// The projects folder as the settings name it, while it is set and isn't a listed project itself
/// (`listed`: the listed projects' paths), there or not.
pub(super) fn root_of(inner: &Inner, listed: &[String]) -> Option<String> {
    let dir = inner.settings.projects_dir.as_deref()?;
    (!dir.trim().is_empty() && !listed.iter().any(|path| same_path(path, dir))).then(|| dir.to_string())
}

/// The projects folder's view for the snapshot (`listed`: the listed projects' paths).
pub(super) fn root_view(inner: &Inner, listed: &[String]) -> Option<RootView> {
    let dir = root_of(inner, listed)?;
    let missing = !Path::new(&dir).is_dir();
    Some(RootView { view: super::snapshot::view_of(inner, &dir, folder_name(&dir)), missing })
}

impl Core {
    /// The projects folder as a place of its own (`root_of`), while it is there.
    pub(super) fn root_folder(&self) -> Option<String> {
        let listed = self.listed_paths();
        let inner = self.lock();
        root_of(&inner, &listed).filter(|dir| Path::new(dir).is_dir())
    }

    /// Where Pitwall's terminals open, chats run and tabs come back (a quit's record, an update's
    /// restart): the listed projects' folders, and the projects folder.
    pub(super) fn terminal_places(&self) -> Vec<String> {
        let mut places = self.listed_paths();
        let root = {
            let inner = self.lock();
            root_of(&inner, &places)
        };
        places.extend(root.filter(|dir| Path::new(dir).is_dir()));
        places
    }

    /// The folders each agent's watch follows (`follow_claude`, `follow_codex`) for the listed
    /// projects `paths`: theirs, then the projects folder while it is there, which holds its own
    /// folder alone (the second, `claude::holds`).
    pub(super) fn agent_folders(&self, paths: &[String]) -> (Vec<String>, Option<String>) {
        let root = {
            let inner = self.lock();
            root_of(&inner, paths)
        }
        .filter(|dir| Path::new(dir).is_dir());
        let mut folders = paths.to_vec();
        folders.extend(root.clone());
        (folders, root)
    }

    /// The projects folder was `was` before the settings changed (`set_projects_dir`, a backup's
    /// settings): unless it still is one of the terminals' places, its tabs are closed (Settings
    /// asked the user first), the laps' own left to their runs; Delta's chat, which runs there,
    /// closes; and the agents follow the folder there is now.
    pub fn root_left(&self, was: Option<String>) {
        if let Some(was) = was {
            let still = self.terminal_places().iter().any(|place| same_path(place, &was));
            if !still {
                let tabs: Vec<u64> = self.lock().terminal_list.iter().filter(|tab| same_path(&tab.path, &was) && !tab.apart).map(|tab| tab.id).collect();
                for id in tabs {
                    self.close_terminal(id);
                }
            }
        }
        self.assistant_folder_left();
        self.follow_agents();
    }

    /// The projects folder as a place of its own now, there or not (`root_of`): what `root_left`
    /// is given after a change.
    pub fn root_place(&self) -> Option<String> {
        let listed = self.listed_paths();
        let inner = self.lock();
        root_of(&inner, &listed)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::core::terminal::Launch;

    fn core_in(tmp: &Path) -> Arc<Core> {
        Core::new(
            CoreConfig {
                registry_dir: tmp.join("registry"),
                claude_dir: tmp.join("claude").join("projects"),
                codex_home: tmp.join("codex"),
                antigravity_home: tmp.join("antigravity"),
                settings_file: tmp.join("config").join("settings.json"),
                claude_settings: tmp.join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        )
    }

    /// Another projects folder closes the old one's tabs, and nothing else: a tab of a listed
    /// project inside it, and one of the laps' own there, keep their shells.
    #[test]
    fn another_projects_folder_closes_the_old_ones_tabs_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("projects");
        let project = root.join("paddock");
        let other = tmp.path().join("elsewhere");
        for folder in [&project, &other] {
            fs::create_dir_all(folder).unwrap();
        }
        let [root, project, other] = [root, project, other].map(|folder| folder.to_string_lossy().into_owned());
        let core = core_in(tmp.path());
        core.add_project(&project).unwrap();
        core.set_projects_dir(Some(root.clone()));
        assert_eq!(core.terminal_places(), [project.clone(), root.clone()]);

        let shell = Launch::Shell { shell: None, elevated: false };
        let in_root = core.open_terminal_as(&root, &shell, None, false, None, false).unwrap().id;
        let in_project = core.open_terminal_as(&project, &shell, None, false, None, false).unwrap().id;
        let lap = core.open_terminal_apart(&root, &shell, "lap".into(), None, None).unwrap().id;

        core.set_projects_dir(Some(other.clone()));
        let open: Vec<u64> = core.lock().terminal_list.iter().map(|tab| tab.id).collect();
        for id in &open {
            core.close_terminal(*id);
        }
        assert_eq!(open, [in_project, lap], "{in_root} stayed");
        assert_eq!(core.terminal_places(), [project, other]);
    }
}
