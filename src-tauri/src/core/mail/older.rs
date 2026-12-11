//! A list past its newest page: as the user comes to the end of a folder's list, the 200 messages
//! below it are read, and the next 200 after them, held in memory with the account's run (a few
//! folders at most) and joined to the newest page each time the list is made. Mail that came
//! meanwhile and pushed messages off the newest page is read again from the server, so the list
//! has no hole between the two.

use super::*;

/// How many folders of an account keep what was read below their newest page.
const FOLDERS: usize = 4;
/// How many messages a folder keeps below its newest page: the list goes no further.
const MOST: usize = 5000;

/// The messages of a folder below its newest page. Memory only.
#[derive(Debug, Clone, Default)]
pub(super) struct Older {
    path: String,
    validity: u32,
    /// The lowest UID held: the next page is read below it.
    floor: u32,
    /// The lowest UID of the newest page when this was last joined to it: everything from `floor`
    /// up to it is held.
    top: u32,
    /// Nothing is left below `floor`.
    done: bool,
    headers: Vec<Header>,
}

impl Older {
    fn more(&self) -> bool {
        !self.done && self.headers.len() < MOST
    }
}

impl Core {
    /// A folder's newest page joined to what is held below it, and whether the list goes on: while
    /// the folder holds more than the page (`exists`, else a full page). A page that moved up since
    /// (new mail pushed messages off it) has what lies between read from the server, a page of
    /// another validity drops what was held, and so does a gap too wide to read at once: the list
    /// starts again at the page. `(exists, next)`: the folder's count and its UIDNEXT, the floor of a
    /// page that holds nothing to show (its newest messages all deleted).
    pub(super) fn mail_with_older(&self, account: &str, path: &str, validity: u32, (exists, next): (Option<u32>, Option<u32>), page: Vec<Header>) -> (Vec<Header>, bool) {
        let below = match exists {
            Some(exists) => exists as usize > page.len(),
            None => page.len() >= PAGE,
        };
        let low = page.iter().map(|header| header.uid).min().or(next.filter(|_| below));
        let held = {
            let mut runs = locked(&self.mail.runs);
            let Some(run) = runs.get_mut(account) else {
                return (page, false);
            };
            if let Some(low) = low {
                run.floors.insert(path.to_string(), (validity, low));
            }
            run.older.retain(|older| older.path != path || older.validity == validity);
            run.older.iter().find(|older| older.path == path).cloned()
        };
        let Some(mut held) = held else {
            return (page, below);
        };
        // The newest page moved up past what is held: read what lies between, once.
        if let Some(low) = low.filter(|low| *low > held.top) {
            let top = held.top;
            match self.mail_work(account, |imap| imap.between(path, validity, top, low - 1, PAGE)) {
                Ok(Some(came)) => match self.mail_held_more(account, path, validity, came, None, Some(low)) {
                    Some(now) => held = now,
                    None => return (page, below),
                },
                // More came than a page: what was held is let go, and the list goes on from the page.
                Ok(None) => {
                    if let Some(run) = locked(&self.mail.runs).get_mut(account) {
                        run.older.retain(|older| older.path != path);
                    }
                    return (page, below);
                }
                // Not read now: the list ends at the page until it is.
                Err(_) => return (page, true),
            }
        }
        let on_page: HashSet<u32> = page.iter().map(|header| header.uid).collect();
        let more = held.more();
        let mut joined = page;
        joined.extend(held.headers.into_iter().filter(|header| !on_page.contains(&header.uid)));
        (joined, more)
    }

    /// What was read for a folder's older pages, added to what is held now (not to a copy taken
    /// before the read: a move or a flag meanwhile stays as it is), with where the next page goes
    /// on (`below`: the next floor, whether none is left, the floor the read began under) and the
    /// newest page's floor (`top`). A new hold when there is none of this validity; the folders
    /// held beyond `FOLDERS` let go, the oldest first. What is held after it.
    fn mail_held_more(&self, account: &str, path: &str, validity: u32, came: Vec<Header>, below: Option<(u32, bool, u32)>, top: Option<u32>) -> Option<Older> {
        let mut runs = locked(&self.mail.runs);
        let run = runs.get_mut(account)?;
        let at = match run.older.iter().position(|older| older.path == path) {
            Some(at) if run.older[at].validity == validity => at,
            Some(at) => {
                run.older.remove(at);
                return None;
            }
            // The page's floor the read began under: what lies above it is the newest page's.
            None => {
                let (_, _, start) = below?;
                run.older.push(Older { path: path.to_string(), validity, floor: start, top: start, done: false, headers: Vec::new() });
                run.older.len() - 1
            }
        };
        let mut older = run.older.remove(at);
        let mut have: HashSet<u32> = older.headers.iter().map(|header| header.uid).collect();
        // Moved meanwhile: what this read saw of them is gone already.
        have.extend(run.gone.iter().filter(|(folder, held, _)| folder == path && *held == validity).map(|(_, _, uid)| *uid));
        older.headers.extend(came.into_iter().filter(|header| !have.contains(&header.uid)));
        if let Some((floor, done, _)) = below {
            older.floor = older.floor.min(floor);
            older.done = done;
        }
        if let Some(top) = top {
            older.top = older.top.max(top);
        }
        run.older.push(older.clone());
        while run.older.len() > FOLDERS {
            run.older.remove(0);
        }
        Some(older)
    }

    /// The next page below a folder's list: the 200 messages under the lowest one held, read and
    /// kept. Nothing is read for a folder whose list has no more.
    pub(super) fn mail_read_older(&self, account: &str, path: &str) -> Result<(), Problem> {
        let (held, floor) = {
            let runs = locked(&self.mail.runs);
            let run = runs.get(account).ok_or(Problem::NotFound)?;
            (run.older.iter().find(|older| older.path == path).map(|older| (older.validity, older.floor, older.more())), run.floors.get(path).copied())
        };
        let (validity, floor) = match (held, floor) {
            (Some((_, _, false)), _) => return Ok(()),
            (Some((validity, floor, true)), _) => (validity, floor),
            (None, Some((validity, low))) => (validity, low),
            (None, None) => return Ok(()),
        };
        let below = self.mail_work(account, |imap| imap.older(path, validity, floor, PAGE))?;
        self.mail_account_on(account)?;
        self.mail_held_more(account, path, validity, below.headers, Some((below.floor, below.done, floor)), None);
        Ok(())
    }

    /// A held header's flags changed: the older pages hold it too.
    pub(super) fn mail_flag_older(&self, item: &ItemId, change: &impl Fn(&mut Header)) {
        if let Some(run) = locked(&self.mail.runs).get_mut(&item.account) {
            for older in run.older.iter_mut().filter(|older| older.path == item.folder) {
                older.headers.iter_mut().filter(|header| header.uid == item.uid).for_each(change);
            }
        }
    }
}

/// The older pages' headers of a run, as `mail_known` lists them.
pub(super) fn known_of<'a>(account: &'a str, run: &'a Run) -> impl Iterator<Item = (ItemId, Header)> + 'a {
    run.older.iter().flat_map(move |older| older.headers.iter().map(move |header| (ItemId::new(account, &older.path, older.validity, header.uid), header.clone())))
}

/// The moves a run remembers, so that a read merged after them doesn't bring their messages back.
const GONE_KEPT: usize = 5_000;

/// Notes messages moved out of their folders (a UID never names another message in its folder's
/// validity).
pub(super) fn note_gone<'a>(run: &mut Run, ids: impl Iterator<Item = &'a ItemId>) {
    run.gone.extend(ids.map(|id| (id.folder.clone(), id.validity, id.uid)));
    while run.gone.len() > GONE_KEPT {
        run.gone.pop_front();
    }
}

/// Drops the messages gone from their folders out of a run's older pages.
pub(super) fn drop_gone(account: &str, run: &mut Run, gone: &impl Fn(&str, &str, u32) -> bool) {
    for older in &mut run.older {
        let path = older.path.clone();
        older.headers.retain(|header| !gone(account, &path, header.uid));
    }
}
