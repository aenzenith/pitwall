//! A chat's Plugins dialog in the core (`crate::plugins` holds the CLI's words): the account and
//! the project folder a chat's calls run as, one change at a time, and what the marketplaces
//! offer, read once as the dialog's Keşfet first asks and held in memory for it alone: dropped
//! when the dialog closes (`plugins_forget`), after ten minutes, for another account, or once a
//! marketplace changed. Nothing of it is written down or logged.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

use super::chat::chat_program;
use super::Core;
use crate::i18n::t;
use crate::plugins::{find, Available, Cli, Details, Installed, MarketAct, Marketplace, OptionField, Outcome, Page, PluginAct, Saved};

/// How long what the marketplaces offer is held.
const HELD_FOR: Duration = Duration::from_secs(10 * 60);
/// The plugins a page of Keşfet shows.
const PAGE: usize = 60;

struct Offer {
    account: Option<PathBuf>,
    at: Instant,
    list: Arc<Vec<Available>>,
}

static OFFER: Mutex<Option<Offer>> = Mutex::new(None);
/// One change at a time: Claude Code holds a lock on its plugins' files while it writes them.
static CHANGING: Mutex<()> = Mutex::new(());

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Core {
    fn plugins_cli(&self, id: u64) -> Result<Cli, String> {
        let (cwd, account) = self.chat_place(id).ok_or_else(|| t!("chatCore.error.gone"))?;
        let program = chat_program().ok_or_else(|| t!("chatCore.error.pluginsNoCli"))?;
        Ok(Cli { program, account, cwd })
    }

    pub fn plugins_installed(&self, id: u64) -> Result<Vec<Installed>, String> {
        self.plugins_cli(id)?.installed()
    }

    /// A page of what the marketplaces offer that `query` finds (`plugins::find`).
    pub fn plugins_find(&self, id: u64, query: &str, offset: usize) -> Result<Page, String> {
        let cli = self.plugins_cli(id)?;
        let held = locked(&OFFER).as_ref().filter(|offer| offer.account == cli.account && offer.at.elapsed() < HELD_FOR).map(|offer| Arc::clone(&offer.list));
        let list = match held {
            Some(list) => list,
            None => {
                let list = Arc::new(cli.available()?);
                *locked(&OFFER) = Some(Offer { account: cli.account.clone(), at: Instant::now(), list: Arc::clone(&list) });
                list
            }
        };
        Ok(find(&list, query, offset, PAGE))
    }

    /// The dialog closed: what the marketplaces offer is let go.
    pub fn plugins_forget(&self) {
        *locked(&OFFER) = None;
    }

    pub fn plugin_details(&self, id: u64, plugin: &str) -> Result<Details, String> {
        self.plugins_cli(id)?.details(plugin)
    }

    pub fn plugin_act(&self, id: u64, act: &PluginAct) -> Result<Outcome, String> {
        let cli = self.plugins_cli(id)?;
        let _one = locked(&CHANGING);
        cli.act(act)
    }

    pub fn plugin_options(&self, id: u64, plugin: &str) -> Result<Vec<OptionField>, String> {
        self.plugins_cli(id)?.options(plugin)
    }

    pub fn plugin_save_options(&self, id: u64, plugin: &str, values: &Map<String, Value>) -> Result<Saved, String> {
        let cli = self.plugins_cli(id)?;
        let _one = locked(&CHANGING);
        cli.save_options(plugin, values)
    }

    pub fn marketplaces(&self, id: u64) -> Result<Vec<Marketplace>, String> {
        self.plugins_cli(id)?.marketplaces()
    }

    pub fn marketplace_act(&self, id: u64, act: &MarketAct) -> Result<Outcome, String> {
        let cli = self.plugins_cli(id)?;
        let outcome = {
            let _one = locked(&CHANGING);
            cli.market(act)?
        };
        // What the marketplaces offer changed with it.
        *locked(&OFFER) = None;
        Ok(outcome)
    }
}
