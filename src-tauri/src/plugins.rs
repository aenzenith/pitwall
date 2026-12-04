//! Claude Code's plugins, for a chat's Plugins dialog (`src/window/chat/dialogs/PluginsDialog.vue`):
//! everything goes through Claude Code's own CLI (`claude plugin …`, `claude plugin marketplace …`),
//! run with no shell, as the chat's account (its folder as `CLAUDE_CONFIG_DIR`, the main one's
//! without the variable), in the chat's project folder. Pitwall writes none of Claude's settings
//! itself. A plugin is named by its id alone (`name@marketplace`, `valid_id`), a scope is one of
//! three words, a marketplace by its name or the source the user typed (`valid_source`), never an
//! option. What a plugin's options hold goes to the CLI on its stdin alone, and its secret ones
//! never come back (the CLI's answer leaves them out). A command a marketplace declares runs only
//! once the user saw it and said yes to it (`--accept-command` with its hash); `-y` is never given.
//! Nothing of it is kept or logged; the window gets names, versions, descriptions and the CLI's
//! failure codes, never a path.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::i18n::t;

/// How long a read of the CLI's lists may take, and a change (an install clones a repository).
const LIST_LIMIT: Duration = Duration::from_secs(90);
const ACT_LIMIT: Duration = Duration::from_secs(300);
/// The longest description, title or detail the window is given.
const TEXT_MAX: usize = 400;
/// The longest command a marketplace declares that is shown before it runs.
const COMMAND_MAX: usize = 4_000;
/// The longest value of a plugin's option.
const VALUE_MAX: usize = 8_192;

/// Where a plugin is installed or switched: for the user in every project, for everyone in this
/// project (`.claude/settings.json`), or for the user in this project alone (`settings.local.json`).
pub const SCOPES: [&str; 3] = ["user", "project", "local"];

/// One part of an id: letters, digits, `.`, `_` and `-`, beginning with a letter or a digit.
fn plain_part(text: &str) -> bool {
    !text.is_empty() && text.len() <= 128 && text.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// A plugin's id as the CLI names it: `name@marketplace`, never an option.
pub fn valid_id(id: &str) -> bool {
    id.split_once('@').is_some_and(|(name, market)| plain_part(name) && plain_part(market))
}

/// A marketplace's name as the CLI lists it.
pub fn valid_market(name: &str) -> bool {
    plain_part(name)
}

/// Where a marketplace is added from, as the user typed it (`owner/repo`, a git or https address,
/// a folder): one line, never an option.
pub fn valid_source(source: &str) -> bool {
    let source = source.trim();
    !source.is_empty() && source.len() <= 500 && !source.starts_with('-') && !source.chars().any(char::is_control)
}

fn valid_scope(scope: &str) -> bool {
    SCOPES.contains(&scope)
}

/// A hash the CLI gave for a command a marketplace declares: 64 hexadecimal digits.
fn valid_sha(sha: &str) -> bool {
    sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// An option's key, as a plugin's manifest names it.
fn valid_key(key: &str) -> bool {
    plain_part(key)
}

/// Text of the CLI's made fit to show: control characters out, `max` characters at most.
fn clean(text: &str, max: usize) -> String {
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= max {
        return text;
    }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

fn cleaned(text: Option<&str>, max: usize) -> Option<String> {
    text.map(|text| clean(text, max)).filter(|text| !text.is_empty())
}

/// A version as the CLI gives it, without the commit a directory's copy carries (`1.0.1-e599fbcef8b3`)
/// and without `unknown`.
fn version(text: Option<&str>) -> Option<String> {
    let text = text?.trim();
    if text.is_empty() || text == "unknown" {
        return None;
    }
    let text = match text.rsplit_once('-') {
        Some((head, commit)) if commit.len() == 12 && commit.bytes().all(|byte| byte.is_ascii_hexdigit()) => head,
        _ => text,
    };
    Some(clean(text, 40))
}

/// The same folder, links followed where both are there.
fn same_folder(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// An installed plugin as the dialog lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub marketplace: String,
    pub display_name: Option<String>,
    pub summary: Option<String>,
    pub version: Option<String>,
    /// `user`, `project`, `local` or `managed`.
    pub scope: String,
    pub enabled: bool,
    /// One of Claude Code's own (`@builtin`): switched, never removed.
    pub builtin: bool,
    /// It has options to set (`configure`).
    pub options: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawInstalled {
    id: String,
    version: Option<String>,
    scope: Option<String>,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    has_user_config: bool,
    display_name: Option<String>,
    summary: Option<String>,
    project_path: Option<String>,
}

/// `plugin list --json`: the plugins of the user and those of `project` (a project's or a
/// folder's own scope names its folder: another project's are left out). Its paths are read for
/// that alone.
pub fn read_installed(stdout: &[u8], project: &Path) -> Option<Vec<Installed>> {
    let items: Vec<Value> = serde_json::from_slice(stdout).ok()?;
    let mut list: Vec<Installed> = items
        .into_iter()
        .filter_map(|item| serde_json::from_value::<RawInstalled>(item).ok())
        .filter(|raw| valid_id(&raw.id))
        .filter(|raw| raw.project_path.as_deref().is_none_or(|path| same_folder(Path::new(path), project)))
        .map(|raw| {
            let (name, marketplace) = raw.id.split_once('@').map(|(name, market)| (name.to_string(), market.to_string())).unwrap_or_default();
            Installed {
                builtin: marketplace == "builtin",
                display_name: cleaned(raw.display_name.as_deref(), 80),
                summary: cleaned(raw.summary.as_deref(), TEXT_MAX),
                version: version(raw.version.as_deref()),
                scope: raw.scope.filter(|scope| matches!(scope.as_str(), "user" | "project" | "local" | "managed")).unwrap_or_else(|| "user".into()),
                enabled: raw.enabled,
                options: raw.has_user_config,
                id: raw.id,
                name,
                marketplace,
            }
        })
        .collect();
    // Claude Code's own after the others; each group by name.
    list.sort_by(|a, b| a.builtin.cmp(&b.builtin).then_with(|| a.name.cmp(&b.name)).then_with(|| a.scope.cmp(&b.scope)));
    Some(list)
}

/// A plugin a marketplace offers (Keşfet).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Available {
    pub id: String,
    pub name: String,
    pub marketplace: String,
    pub description: Option<String>,
    pub version: Option<String>,
    /// How many installed it, where the marketplace says.
    pub installs: Option<u64>,
}

/// `plugin list --available --json`: what every marketplace offers (thousands); of each only its
/// id, name, marketplace, description, version and count are read, never its source.
pub fn read_available(stdout: &[u8]) -> Option<Vec<Available>> {
    #[derive(Deserialize)]
    struct Listing {
        #[serde(default)]
        available: Vec<Value>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Raw {
        plugin_id: String,
        name: Option<String>,
        description: Option<String>,
        marketplace_name: Option<String>,
        version: Option<String>,
        install_count: Option<u64>,
    }
    let listing: Listing = serde_json::from_slice(stdout).ok()?;
    let mut list: Vec<Available> = listing
        .available
        .into_iter()
        .filter_map(|item| serde_json::from_value::<Raw>(item).ok())
        .filter(|raw| valid_id(&raw.plugin_id))
        .map(|raw| {
            let (name, marketplace) = raw.plugin_id.split_once('@').map(|(name, market)| (name.to_string(), market.to_string())).unwrap_or_default();
            Available {
                name: raw.name.filter(|named| plain_part(named)).unwrap_or(name),
                marketplace: raw.marketplace_name.filter(|market| plain_part(market)).unwrap_or(marketplace),
                description: cleaned(raw.description.as_deref(), TEXT_MAX),
                version: version(raw.version.as_deref()),
                installs: raw.install_count,
                id: raw.plugin_id,
            }
        })
        .collect();
    list.sort_by(|a, b| b.installs.unwrap_or(0).cmp(&a.installs.unwrap_or(0)).then_with(|| a.name.cmp(&b.name)));
    Some(list)
}

/// One page of a search of what the marketplaces offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Page {
    pub total: usize,
    pub items: Vec<Available>,
}

/// The plugins whose name, marketplace or description hold every word of `query`, those whose
/// name holds it first, then by how many installed them; `count` of them from `offset` on.
pub fn find(list: &[Available], query: &str, offset: usize, count: usize) -> Page {
    let query = query.trim().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<(u8, &Available)> = list
        .iter()
        .filter_map(|plugin| {
            if words.is_empty() {
                return Some((0, plugin));
            }
            let name = plugin.name.to_lowercase();
            let rest = format!("{} {}", plugin.marketplace.to_lowercase(), plugin.description.as_deref().unwrap_or_default().to_lowercase());
            if !words.iter().all(|word| name.contains(word) || rest.contains(word)) {
                return None;
            }
            let rank = if name == query {
                0
            } else if name.starts_with(&query) {
                1
            } else if words.iter().all(|word| name.contains(word)) {
                2
            } else {
                3
            };
            Some((rank, plugin))
        })
        .collect();
    // Stable: within a rank the list's own order (by installs) stays.
    found.sort_by_key(|(rank, _)| *rank);
    Page { total: found.len(), items: found.into_iter().skip(offset).take(count).map(|(_, plugin)| plugin.clone()).collect() }
}

/// What the dialog asks to be done with a plugin.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PluginAct {
    /// `accept`: the hash of the command the marketplace declares for it, once the user saw it.
    Install { plugin: String, scope: String, accept: Option<String> },
    Enable { plugin: String, scope: String },
    Disable { plugin: String, scope: String },
    Update { plugin: String, scope: String, accept: Option<String> },
    Uninstall { plugin: String, scope: String },
}

/// The CLI's words for `act`, checked; none for an id, a scope or a hash that isn't one, or for
/// removing one of Claude Code's own.
pub fn act_args(act: &PluginAct) -> Option<Vec<String>> {
    let (verb, plugin, scope, accept) = match act {
        PluginAct::Install { plugin, scope, accept } => ("install", plugin, scope, accept.as_deref()),
        PluginAct::Enable { plugin, scope } => ("enable", plugin, scope, None),
        PluginAct::Disable { plugin, scope } => ("disable", plugin, scope, None),
        PluginAct::Update { plugin, scope, accept } => ("update", plugin, scope, accept.as_deref()),
        PluginAct::Uninstall { plugin, scope } => ("uninstall", plugin, scope, None),
    };
    if !valid_id(plugin) || !valid_scope(scope) || accept.is_some_and(|sha| !valid_sha(sha)) {
        return None;
    }
    if verb == "uninstall" && plugin.ends_with("@builtin") {
        return None;
    }
    let mut args: Vec<String> = ["plugin", verb, plugin.as_str(), "--json", "-s", scope.as_str()].map(str::to_string).to_vec();
    if let Some(sha) = accept {
        args.extend(["--accept-command".to_string(), sha.to_ascii_lowercase()]);
    }
    Some(args)
}

/// What the dialog asks to be done with a marketplace.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MarketAct {
    Add { source: String },
    Update { name: String },
    Remove { name: String },
}

/// The CLI's words for `act`, checked. A marketplace is added for the user (the CLI's default).
pub fn market_args(act: &MarketAct) -> Option<Vec<String>> {
    let args: Vec<&str> = match act {
        MarketAct::Add { source } if valid_source(source) => vec!["plugin", "marketplace", "add", source.trim(), "--json"],
        MarketAct::Update { name } if valid_market(name) => vec!["plugin", "marketplace", "update", name, "--json"],
        MarketAct::Remove { name } if valid_market(name) => vec!["plugin", "marketplace", "remove", name, "--json"],
        _ => return None,
    };
    Some(args.into_iter().map(str::to_string).collect())
}

/// A command a marketplace declares for a plugin (one it installs by running, or the helper that
/// fetches its archive), shown to the user before it runs: its text and the hash to accept it by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Shown {
    pub command: String,
    pub sha: String,
}

/// How a change went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub ok: bool,
    /// The CLI's failure code (`not_found`, `command_source_refused`…), a word.
    pub code: Option<String>,
    /// The CLI's message of a failure, without a path or an email (`short_error`).
    pub detail: Option<String>,
    /// A command that waits for the user's yes.
    pub command: Option<Shown>,
    /// An update that found nothing newer (`up_to_date`) or took one (`updated`).
    pub update: Option<String>,
}

/// The last line of `stdout` that is a JSON object: what a `--json` run printed.
fn last_object(stdout: &[u8]) -> Option<Map<String, Value>> {
    String::from_utf8_lossy(stdout).lines().rev().find_map(|line| serde_json::from_str::<Map<String, Value>>(line.trim()).ok())
}

fn word(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).filter(|word| !word.is_empty() && word.len() <= 64 && word.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')).map(str::to_string)
}

/// A change's answer (`install|enable|disable|update|uninstall --json`, `marketplace … --json`).
pub fn read_outcome(output: &Output) -> Outcome {
    let Some(fields) = last_object(&output.stdout) else {
        let said = String::from_utf8_lossy(&output.stderr);
        let detail = said.lines().map(str::trim).rfind(|line| !line.is_empty()).map(crate::chat::wire::short_error);
        return Outcome { ok: output.status.success(), code: None, detail: detail.filter(|_| !output.status.success()), command: None, update: None };
    };
    let ok = fields.get("outcome").and_then(Value::as_str) == Some("ok");
    let command = fields.get("shownCommand").and_then(Value::as_object).and_then(|shown| {
        let sha = shown.get("sha256").and_then(Value::as_str).filter(|sha| valid_sha(sha))?;
        let command = shown.get("command").and_then(Value::as_str).filter(|command| !command.trim().is_empty())?;
        let command: String = command.chars().filter(|c| !c.is_control() || *c == '\n' || *c == '\t').take(COMMAND_MAX).collect();
        Some(Shown { command, sha: sha.to_ascii_lowercase() })
    });
    Outcome {
        ok,
        code: if ok { None } else { word(fields.get("failureCode")) },
        detail: if ok { None } else { fields.get("message").and_then(Value::as_str).map(crate::chat::wire::short_error) },
        command: command.filter(|_| !ok),
        update: word(fields.get("updateOutcome")),
    }
}

/// What a plugin holds, from `plugin details` (which prints text alone): its parts by kind and
/// what it adds to every session, in tokens. A line that doesn't read is left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub parts: Vec<Part>,
    /// `~80`, `~1.2k`: the tokens it adds to every session.
    pub always_on: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Part {
    /// `skills`, `agents`, `commands`, `hooks`, `mcp` or `lsp`.
    pub kind: &'static str,
    pub count: u32,
}

pub fn read_details(text: &str) -> Details {
    const KINDS: [(&str, &str); 6] = [("Skills", "skills"), ("Agents", "agents"), ("Commands", "commands"), ("Hooks", "hooks"), ("MCP servers", "mcp"), ("LSP servers", "lsp")];
    let mut details = Details::default();
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("Always-on:") {
            let amount: String = rest.trim().chars().take_while(|c| *c == '~' || c.is_ascii_digit() || matches!(c, '.' | ',' | 'k' | 'K' | 'M')).collect();
            if amount.chars().any(|c| c.is_ascii_digit()) {
                details.always_on = Some(amount);
            }
            continue;
        }
        for (label, kind) in KINDS {
            let Some(rest) = line.strip_prefix(label).and_then(|rest| rest.strip_prefix(" (")) else {
                continue;
            };
            let Some(count) = rest.split_once(')').and_then(|(count, _)| count.parse::<u32>().ok()) else {
                continue;
            };
            if !details.parts.iter().any(|part| part.kind == kind) {
                details.parts.push(Part { kind, count });
            }
        }
    }
    details
}

/// One of a plugin's options, as its form shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionField {
    pub key: String,
    pub title: Option<String>,
    pub description: Option<String>,
    /// `string`, `number` or `boolean`.
    pub kind: String,
    /// The values it may take, when it lists them.
    pub choices: Vec<String>,
    pub required: bool,
    /// A secret: drawn masked, never shown, and kept as it is when left empty.
    pub secret: bool,
    pub multiple: bool,
    /// What it holds now; never a secret's.
    pub value: Option<String>,
    /// It holds a value of the user's.
    pub set: bool,
}

/// A value as the form shows it: a list joined by commas.
fn shown_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(on) => Some(on.to_string()),
        Value::Array(items) => Some(items.iter().filter_map(shown_value).collect::<Vec<_>>().join(", ")),
        _ => None,
    }
}

/// `plugin configure <id> --json`: the plugin's options, what each holds (a secret's left out, as
/// the CLI leaves it out) and which the user set.
pub fn read_options(stdout: &[u8]) -> Option<Vec<OptionField>> {
    let fields = last_object(stdout)?;
    let schema = fields.get("schema").and_then(Value::as_object)?;
    let inputs = fields.get("inputs").and_then(Value::as_object);
    let choices = fields.get("choices").and_then(Value::as_object);
    let configured: Vec<&str> = fields.get("configured").and_then(Value::as_array).map(|keys| keys.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let mut list = Vec::new();
    for (key, spec) in schema {
        if !valid_key(key) {
            continue;
        }
        let text = |name: &str, max: usize| cleaned(spec.get(name).and_then(Value::as_str), max);
        let secret = spec.get("sensitive").and_then(Value::as_bool) == Some(true);
        let kind = match spec.get("type").and_then(Value::as_str) {
            Some("number") => "number",
            Some("boolean") => "boolean",
            _ => "string",
        };
        let listed = choices.and_then(|choices| choices.get(key)).or_else(|| spec.get("options"));
        let choices: Vec<String> = listed.and_then(Value::as_array).map(|items| items.iter().filter_map(Value::as_str).map(|choice| clean(choice, 120)).collect()).unwrap_or_default();
        let value = if secret { None } else { inputs.and_then(|inputs| inputs.get(key)).and_then(shown_value).map(|value| value.chars().take(VALUE_MAX).collect()) };
        list.push(OptionField {
            key: key.clone(),
            title: text("title", 120),
            description: text("description", TEXT_MAX),
            kind: kind.into(),
            choices,
            required: spec.get("required").and_then(Value::as_bool) == Some(true),
            secret,
            multiple: spec.get("multiple").and_then(Value::as_bool) == Some(true),
            value,
            set: configured.contains(&key.as_str()),
        });
    }
    Some(list)
}

/// What the form saves, as the CLI reads it on its stdin: an object of single-line strings, each
/// key one the user filled in (one left out keeps its value). None when a key or a value isn't one.
pub fn options_input(values: &Map<String, Value>) -> Option<Vec<u8>> {
    let mut out = Map::new();
    for (key, value) in values {
        let text = value.as_str()?;
        if !valid_key(key) || text.len() > VALUE_MAX || text.chars().any(char::is_control) {
            return None;
        }
        out.insert(key.clone(), Value::String(text.to_string()));
    }
    serde_json::to_vec(&Value::Object(out)).ok()
}

/// How a save of the options went: the option the CLI refused and why, in its words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub ok: bool,
    pub option: Option<String>,
    pub detail: Option<String>,
}

pub fn read_saved(output: &Output) -> Saved {
    let Some(fields) = last_object(&output.stdout) else {
        return Saved { ok: false, option: None, detail: None };
    };
    if let Some(refused) = fields.get("refused").and_then(Value::as_object) {
        let option = refused.get("option").and_then(Value::as_str).filter(|key| valid_key(key)).map(str::to_string);
        let detail = refused.get("message").and_then(Value::as_str).map(crate::chat::wire::short_error);
        return Saved { ok: false, option, detail };
    }
    Saved { ok: output.status.success() && fields.contains_key("saved"), option: None, detail: None }
}

/// A marketplace as the dialog lists it: its name and where it comes from, as a repository or an
/// address (no sign-in in it), a folder by its name alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Marketplace {
    pub name: String,
    pub source: String,
}

/// An address without what signs in to it or asks of it (`user:token@`, `?…`).
fn bare_url(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let rest = match rest.split_once('/') {
        Some((host, path)) => format!("{}/{path}", host.rsplit('@').next().unwrap_or(host)),
        None => rest.rsplit('@').next().unwrap_or(rest).to_string(),
    };
    clean(&if scheme.is_empty() { rest } else { format!("{scheme}://{rest}") }, 200)
}

pub fn read_marketplaces(stdout: &[u8]) -> Option<Vec<Marketplace>> {
    let items: Vec<Value> = serde_json::from_slice(stdout).ok()?;
    Some(
        items
            .iter()
            .filter_map(|item| {
                let name = item.get("name").and_then(Value::as_str).filter(|name| valid_market(name))?.to_string();
                let text = |key: &str| item.get(key).and_then(Value::as_str).filter(|text| !text.is_empty());
                let source = if let Some(repo) = text("repo") {
                    clean(repo, 200)
                } else if let Some(url) = text("url") {
                    bare_url(url)
                } else if let Some(path) = text("path") {
                    Path::new(path).file_name().map(|name| clean(&name.to_string_lossy(), 120)).unwrap_or_default()
                } else {
                    String::new()
                };
                Some(Marketplace { name, source })
            })
            .collect(),
    )
}

/// The CLI as a chat's account and project run it.
pub struct Cli {
    pub program: PathBuf,
    /// The account's folder; none: the main one, which never gets the variable.
    pub account: Option<PathBuf>,
    /// The chat's project folder: a project's own scope is its.
    pub cwd: PathBuf,
}

impl Cli {
    /// `args` as a command: no shell, Claude's session variables out, nothing that can ask
    /// (git's prompt off, no credential manager's window, ssh asks a program that says no).
    pub fn command(&self, args: &[String]) -> Command {
        let dir = self.account.as_ref().map(|dir| dir.to_string_lossy().into_owned());
        let mut command = match &dir {
            Some(dir) => crate::process::terminal_command(&self.program, &[(crate::accounts::ENV, dir.as_str())]),
            None => {
                let mut command = crate::process::terminal_command(&self.program, &[]);
                command.env_remove(crate::accounts::ENV);
                command
            }
        };
        crate::process::without_session_vars(&mut command);
        command.args(args).current_dir(&self.cwd).env("GIT_TERMINAL_PROMPT", "0").env("GCM_INTERACTIVE", "never");
        #[cfg(unix)]
        command.env("SSH_ASKPASS", "/usr/bin/false").env("SSH_ASKPASS_REQUIRE", "force");
        command
    }

    fn run(&self, args: &[String], input: Option<Vec<u8>>, limit: Duration) -> Result<Output, String> {
        if !self.cwd.is_dir() {
            return Err(t!("chatCore.error.gone"));
        }
        crate::process::output_within_given(&mut self.command(args), input, limit).map_err(|error| {
            if error.kind() == std::io::ErrorKind::TimedOut {
                t!("chatCore.error.pluginsSlow")
            } else {
                t!("chatCore.error.start", error = error)
            }
        })
    }

    fn read<T>(&self, args: &[&str], limit: Duration, read: impl FnOnce(&Output) -> Option<T>) -> Result<T, String> {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let output = self.run(&args, None, limit)?;
        read(&output).ok_or_else(|| t!("chatCore.error.pluginsUnread"))
    }

    pub fn installed(&self) -> Result<Vec<Installed>, String> {
        self.read(&["plugin", "list", "--json"], LIST_LIMIT, |output| read_installed(&output.stdout, &self.cwd))
    }

    pub fn available(&self) -> Result<Vec<Available>, String> {
        self.read(&["plugin", "list", "--available", "--json"], LIST_LIMIT, |output| read_available(&output.stdout))
    }

    pub fn details(&self, plugin: &str) -> Result<Details, String> {
        if !valid_id(plugin) {
            return Err(t!("chatCore.error.refused"));
        }
        self.read(&["plugin", "details", plugin], LIST_LIMIT, |output| output.status.success().then(|| read_details(&String::from_utf8_lossy(&output.stdout))))
    }

    pub fn act(&self, act: &PluginAct) -> Result<Outcome, String> {
        let args = act_args(act).ok_or_else(|| t!("chatCore.error.refused"))?;
        Ok(read_outcome(&self.run(&args, None, ACT_LIMIT)?))
    }

    pub fn market(&self, act: &MarketAct) -> Result<Outcome, String> {
        let args = market_args(act).ok_or_else(|| t!("chatCore.error.refused"))?;
        Ok(read_outcome(&self.run(&args, None, ACT_LIMIT)?))
    }

    pub fn marketplaces(&self) -> Result<Vec<Marketplace>, String> {
        self.read(&["plugin", "marketplace", "list", "--json"], LIST_LIMIT, |output| read_marketplaces(&output.stdout))
    }

    pub fn options(&self, plugin: &str) -> Result<Vec<OptionField>, String> {
        if !valid_id(plugin) {
            return Err(t!("chatCore.error.refused"));
        }
        self.read(&["plugin", "configure", plugin, "--json"], LIST_LIMIT, |output| read_options(&output.stdout))
    }

    /// The values go on the CLI's stdin, never on its command line.
    pub fn save_options(&self, plugin: &str, values: &Map<String, Value>) -> Result<Saved, String> {
        let input = options_input(values).filter(|_| valid_id(plugin)).ok_or_else(|| t!("chatCore.error.refused"))?;
        let args: Vec<String> = ["plugin", "configure", plugin, "--values-stdin", "--json"].map(str::to_string).to_vec();
        Ok(read_saved(&self.run(&args, Some(input), LIST_LIMIT)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// No word the window sends becomes an option of the CLI's or reaches a shell: an id, a scope,
    /// a hash, a marketplace's name or source that isn't one is refused before anything runs (one
    /// dataset over each), one of Claude Code's own is never removed, and `-y` is never among the
    /// words, so a command a marketplace declares runs only by the hash of the one the user saw.
    #[test]
    fn nothing_the_window_sends_becomes_an_option() {
        let scope = || "user".to_string();
        for plugin in ["--help", "-y@x", "a@-b", "a", "@x", "a@", "a b@x", "a;rm@x", "a@x@y", "../a@x", "a@x/../y", "a\n@x", ""] {
            for act in [
                PluginAct::Install { plugin: plugin.into(), scope: scope(), accept: None },
                PluginAct::Enable { plugin: plugin.into(), scope: scope() },
                PluginAct::Disable { plugin: plugin.into(), scope: scope() },
                PluginAct::Update { plugin: plugin.into(), scope: scope(), accept: None },
                PluginAct::Uninstall { plugin: plugin.into(), scope: scope() },
            ] {
                assert_eq!(act_args(&act), None, "{act:?}");
            }
        }
        for scope in ["managed", "--global", "user ", "USER", ""] {
            assert_eq!(act_args(&PluginAct::Enable { plugin: "a@x".into(), scope: scope.into() }), None, "{scope}");
        }
        for accept in ["-y", "abc", &"g".repeat(64), &format!("{} -y", "a".repeat(64))] {
            assert_eq!(act_args(&PluginAct::Install { plugin: "a@x".into(), scope: scope(), accept: Some(accept.into()) }), None, "{accept}");
        }
        assert_eq!(act_args(&PluginAct::Uninstall { plugin: "cc-plugin-privacy@builtin".into(), scope: scope() }), None);
        for act in [MarketAct::Add { source: "--claudeai".into() }, MarketAct::Add { source: "a\nb".into() }, MarketAct::Add { source: " ".into() }, MarketAct::Update { name: "-x".into() }, MarketAct::Remove { name: "a/b".into() }] {
            assert_eq!(market_args(&act), None, "{act:?}");
        }

        let sha = "A".repeat(64);
        let args = act_args(&PluginAct::Install { plugin: "frontend-design@anthropic-plugin-directory".into(), scope: "project".into(), accept: Some(sha) }).unwrap();
        assert_eq!(args, ["plugin", "install", "frontend-design@anthropic-plugin-directory", "--json", "-s", "project", "--accept-command", &"a".repeat(64)]);
        let all = [
            act_args(&PluginAct::Update { plugin: "a@x".into(), scope: "local".into(), accept: None }).unwrap(),
            act_args(&PluginAct::Uninstall { plugin: "a@x".into(), scope: "project".into() }).unwrap(),
            market_args(&MarketAct::Add { source: " owner/repo ".into() }).unwrap(),
        ];
        assert_eq!(all[2], ["plugin", "marketplace", "add", "owner/repo", "--json"]);
        for args in all.iter().chain([&args]) {
            assert!(!args.iter().any(|arg| arg == "-y" || arg == "--yes"), "{args:?}");
        }
    }

    /// A plugin's options go to the CLI on its stdin alone: the command line names the plugin and
    /// nothing of what was typed, a value that isn't one line (or a key that isn't one) refuses the
    /// whole save, and a secret the CLI reads back is never handed to the window.
    #[test]
    fn options_go_on_stdin_alone_and_secrets_never_come_back() {
        let values = json!({ "API_KEY": "sk-live-very-secret", "team": "Platform" });
        let input = options_input(values.as_object().unwrap()).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&input).unwrap(), values);
        let cli = Cli { program: PathBuf::from("/usr/bin/true"), account: None, cwd: std::env::temp_dir() };
        let args: Vec<String> = ["plugin", "configure", "linear@acme", "--values-stdin", "--json"].map(str::to_string).to_vec();
        let line: Vec<String> = cli.command(&args).get_args().map(|arg| arg.to_string_lossy().into_owned()).collect();
        assert!(!line.iter().any(|arg| arg.contains("secret") || arg.contains("Platform")), "{line:?}");
        for bad in [json!({ "API_KEY": "line\nbreak" }), json!({ "--x": "1" }), json!({ "k": 5 }), json!({ "k": "a".repeat(VALUE_MAX + 1) })] {
            assert_eq!(options_input(bad.as_object().unwrap()), None, "{bad}");
        }

        // What 2.1.336 prints for a plugin with a secret: its value is never in `inputs`.
        let printed = json!({
            "pluginId": "linear@acme", "displayName": "linear",
            "schema": {
                "API_KEY": { "type": "string", "title": "API key", "sensitive": true, "required": true },
                "team": { "type": "string", "title": "Team", "options": ["Platform", "Web"] },
                "mine": { "type": "boolean", "title": "Only mine", "default": false }
            },
            "inputs": { "team": "Platform", "mine": true, "API_KEY": "sk-should-never-show" },
            "choices": { "team": ["Platform", "Web"] },
            "configured": ["API_KEY", "team"], "unconfigured": ["mine"]
        });
        let fields = read_options(printed.to_string().as_bytes()).unwrap();
        let key = fields.iter().find(|field| field.key == "API_KEY").unwrap();
        assert!(key.secret && key.set && key.required && key.value.is_none());
        let team = fields.iter().find(|field| field.key == "team").unwrap();
        assert_eq!((team.value.as_deref(), team.choices.clone()), (Some("Platform"), vec!["Platform".to_string(), "Web".to_string()]));
        assert!(!serde_json::to_string(&fields).unwrap().contains("sk-should-never-show"));
    }

    /// The list of what is installed holds the user's plugins and this project's, never another
    /// project's (the CLI lists every project's), and no path goes to the window.
    #[test]
    fn another_projects_plugins_are_left_out() {
        let tmp = tempfile::tempdir().unwrap();
        let (here, there) = (tmp.path().join("here"), tmp.path().join("there"));
        std::fs::create_dir_all(&here).unwrap();
        std::fs::create_dir_all(&there).unwrap();
        let printed = json!([
            { "id": "frontend-design@anthropic-plugin-directory", "version": "1.1.1-e599fbcef8b3", "scope": "user", "enabled": true, "installPath": "/Users/x/.claude/plugins/cache/a", "projectEnabled": false },
            { "id": "commit-commands@anthropic-plugin-directory", "version": "1.0.1", "scope": "project", "enabled": true, "projectPath": here, "projectEnabled": true },
            { "id": "deploy@acme", "scope": "local", "enabled": false, "projectPath": there },
            { "id": "cc-plugin-privacy@builtin", "version": "unknown", "scope": "user", "enabled": true, "hasUserConfig": true, "displayName": "Privacy", "summary": "Blocks your email" },
            { "id": "--bad", "scope": "user", "enabled": true }
        ]);
        let list = read_installed(printed.to_string().as_bytes(), &here).unwrap();
        let ids: Vec<&str> = list.iter().map(|plugin| plugin.id.as_str()).collect();
        assert_eq!(ids, ["commit-commands@anthropic-plugin-directory", "frontend-design@anthropic-plugin-directory", "cc-plugin-privacy@builtin"]);
        assert_eq!(list[1].version.as_deref(), Some("1.1.1"));
        assert!(list[2].builtin && list[2].options && list[2].version.is_none());
        let sent = serde_json::to_string(&list).unwrap();
        assert!(!sent.contains("/Users/") && !sent.contains(&*here.to_string_lossy()), "{sent}");
    }
}
