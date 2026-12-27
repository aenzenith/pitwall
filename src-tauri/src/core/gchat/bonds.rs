//! The chats bound to projects: a project's agents reach these and no other. A space, a group chat
//! or a direct message is bound by the user alone, to every project at once (`EVERYWHERE`), to as
//! many as they like, or both: a project's own bond then goes before the one for all. Each says
//! what the agents may do there. A new bond asks before each message.

use super::*;

/// In place of a project's folder: every project, those added later too. Said outright, so that a
/// call without a folder never means all of them.
pub const EVERYWHERE: &str = "*";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bound {
    /// The project's folder, or `EVERYWHERE`.
    pub path: String,
    pub project: String,
    pub space: String,
    pub name: String,
    pub kind: ChatKind,
    pub agents: ChatRight,
    /// It is still among the user's chats (true too while the list isn't read yet).
    pub there: bool,
}

/// A project's chats as a backup brings them: what an agent may write unasked is never the file's to
/// say, so a chat that let it asks again.
pub(in crate::core) fn brought(mut chats: Vec<ProjectChat>) -> Vec<ProjectChat> {
    for chat in &mut chats {
        if chat.agents == ChatRight::Send {
            chat.agents = ChatRight::Ask;
        }
    }
    chats
}

/// The projects' own bonds `which` holds for go, and a project's settings that then hold nothing.
fn chats_let_go(settings: &mut crate::settings::Settings, which: impl Fn(&ProjectChat) -> bool) {
    settings.projects.retain(|_, project| {
        let had = project.gchat.len();
        project.gchat.retain(|chat| !which(chat));
        project.gchat.len() == had || *project != crate::settings::ProjectSettings::default()
    });
}

impl Core {
    /// Every bond: those for all projects, then the listed projects' own, in the projects' order.
    pub(super) fn gchat_bound_all(&self) -> Vec<Bound> {
        let of = |path: &str, project: &str, chats: Vec<ProjectChat>| -> Vec<Bound> {
            chats.into_iter().map(|chat| Bound { path: path.into(), project: project.into(), space: chat.space, name: chat.name, kind: chat.kind, agents: chat.agents, there: true }).collect()
        };
        let mut bound: Vec<Bound> = {
            let inner = self.lock();
            let all = of(EVERYWHERE, "", inner.settings.integrations.gchat.everywhere.clone());
            all.into_iter().chain(listed(&inner).into_iter().flat_map(|path| of(&path, &super::super::signals::name_of(&inner, &path), inner.settings.project(&path).gchat))).collect()
        };
        let state = locked(&self.gchat.state);
        if state.synced_at.is_some() {
            for chat in &mut bound {
                chat.there = state.rooms.contains_key(&chat.space);
            }
        }
        bound
    }

    /// The projects a chat is bound to by a bond of their own.
    pub(super) fn gchat_projects_of(&self, space: &str) -> Vec<String> {
        self.gchat_bound_all().into_iter().filter(|chat| chat.space == space && chat.path != EVERYWHERE).map(|chat| chat.path).collect()
    }

    fn gchat_chats_change(&self, path: &str, change: impl FnOnce(&mut Vec<ProjectChat>)) -> Result<(), Problem> {
        {
            let mut inner = self.lock();
            let path = listed(&inner).into_iter().find(|known| same_path(known, path)).ok_or(Problem::NotFound)?;
            let mut project = inner.settings.project(&path);
            change(&mut project.gchat);
            if project == crate::settings::ProjectSettings::default() {
                inner.settings.projects.remove(&path);
            } else {
                inner.settings.projects.insert(path, project);
            }
        }
        self.save_settings();
        Ok(())
    }

    /// Binds a chat of the user's to a project, or to every one (`EVERYWHERE`), or changes what the
    /// agents may do there. As it is bound to all, a project's bond that says the same goes: it follows
    /// the one for all from then on.
    pub fn gchat_bind(&self, space: &str, path: &str, agents: ChatRight) -> Result<GChatView, Problem> {
        let known = {
            let state = locked(&self.gchat.state);
            state.rooms.get(space).map(|room| (state.title_of(room), room.kind()))
        };
        let held = self.gchat_bound_all().into_iter().find(|chat| chat.space == space && (chat.path == EVERYWHERE || same_path(&chat.path, path))).map(|chat| (chat.name, chat.kind));
        // Only a chat the user is in is bound; one bound before may still have its right changed
        // while it can't be reached. An app's isn't: what is written there may set things off.
        match &known {
            Some((_, ChatKind::App)) => return Err(Problem::Refused),
            None if held.is_none() => return Err(Problem::NotFound),
            _ => {}
        }
        // Whether it is a new bond.
        let put = |chats: &mut Vec<ProjectChat>| match chats.iter_mut().find(|chat| chat.space == space) {
            Some(chat) => {
                chat.agents = agents;
                false
            }
            None => {
                let (name, kind) = known.or(held).unwrap_or_default();
                chats.push(ProjectChat { space: space.into(), name, kind, agents });
                true
            }
        };
        if path == EVERYWHERE {
            {
                let mut inner = self.lock();
                if put(&mut inner.settings.integrations.gchat.everywhere) {
                    chats_let_go(&mut inner.settings, |chat| chat.space == space && chat.agents == agents);
                }
            }
            self.save_settings();
        } else {
            self.gchat_chats_change(path, |chats| {
                put(chats);
            })?;
        }
        self.gchat_bonds_changed(space)
    }

    /// Takes a project's own bond away: the one for every project, if there is one, holds for it
    /// again. The one for every project goes with the projects' own, which stood beside it.
    pub fn gchat_unbind(&self, space: &str, path: &str) -> Result<GChatView, Problem> {
        if path == EVERYWHERE {
            {
                let mut inner = self.lock();
                inner.settings.integrations.gchat.everywhere.retain(|chat| chat.space != space);
                chats_let_go(&mut inner.settings, |chat| chat.space == space);
            }
            self.save_settings();
        } else {
            self.gchat_chats_change(path, |chats| chats.retain(|chat| chat.space != space))?;
        }
        self.gchat_bonds_changed(space)
    }

    fn gchat_bonds_changed(&self, space: &str) -> Result<GChatView, Problem> {
        self.gchat_asks_let_go(space);
        self.notify();
        self.emit(CoreEvent::GChatChanged);
        Ok(self.gchat_view())
    }

    /// The chats' names kept with their bonds follow Google's.
    pub(super) fn gchat_named_again(&self) {
        let names: HashMap<String, (String, ChatKind)> = {
            let state = locked(&self.gchat.state);
            state.rooms.iter().map(|(space, room)| (space.clone(), (state.title_of(room), room.kind()))).filter(|(_, (name, _))| !name.is_empty()).collect()
        };
        let changed = {
            let mut inner = self.lock();
            let mut changed = false;
            let settings = &mut inner.settings;
            for chat in settings.projects.values_mut().flat_map(|project| &mut project.gchat).chain(&mut settings.integrations.gchat.everywhere) {
                if let Some((name, kind)) = names.get(&chat.space).filter(|(name, kind)| *name != chat.name || *kind != chat.kind) {
                    chat.name.clone_from(name);
                    chat.kind = *kind;
                    changed = true;
                }
            }
            changed
        };
        if changed {
            self.save_settings();
        }
    }
}
