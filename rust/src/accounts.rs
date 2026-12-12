//! Everything the accounts window can do to an account: add, rename, replace its key,
//! remove, hide. Runs on the worker; the window only shows rows and sends requests.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::app;
use crate::provider::Provider;
use crate::config::{self, Config, SESSION_LIST, TOKEN_LIST};
use crate::credentials::is_oauth_token;
use crate::format::pct;
use crate::http::{self, FetchError};
use crate::i18n::{fill, t};
pub use crate::model::RowKind;
use crate::model::{to_reading, Reading};
use crate::secrets::{self, key_account, KeyKind};

/// One row of the accounts window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountRow {
    pub name: String,
    pub kind: RowKind,
    /// Whether the key sits in the system's key store rather than in the config file.
    pub in_store: bool,
    /// A Claude Code login hidden from the menu.
    pub hidden: bool,
    pub status: String,
    pub credits_session: String,
    #[cfg(target_os = "macos")]
    pub display_name: String,
    #[cfg(target_os = "macos")]
    pub local_login: Option<String>,
    #[cfg(target_os = "macos")]
    pub billing_identity: Option<String>,
    #[cfg(target_os = "macos")]
    pub meters: Vec<(String, Option<f64>)>,
}

impl AccountRow {
    /// Only accounts added to the app have a name and a key of their own to change.
    /// Claude Code logins belong to Claude Code; they can only be hidden.
    pub fn editable(&self) -> bool {
        !matches!(self.kind, RowKind::ClaudeCode | RowKind::Codex)
    }

    pub fn type_text(&self) -> &'static str {
        self.kind.type_text()
    }

    /// Where the key is kept. The key itself is never shown.
    pub fn key_text(&self) -> &'static str {
        match self.kind {
            RowKind::ClaudeCode => t().key_claude_code,
            RowKind::Codex => "Codex CLI",
            _ if self.in_store => t().key_in_keychain,
            _ => t().key_in_config,
        }
    }
}

/// An edit the accounts window asks for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum EditRequest {
    Billing { link: crate::billing::Link, remove: bool },
    AddApi { provider: Provider, name: String, key: String },
    RemoveApi { provider: Provider, name: String },
    AddCodex { name: String, home: String },
    RemoveCodex { name: String },
    SetCreditsSession { name: String, session: String },
    Add { name: String, key: String, #[serde(default)] org_id: String },
    Rename { name: String, kind: RowKind, to: String },
    ReplaceKey { name: String, kind: RowKind, key: String, #[serde(default)] org_id: String },
    Remove { name: String },
    SetCodexHidden { name: String, hidden: bool },
    SetHidden { name: String, hidden: bool },
}

/// How an edit went, in words the window shows as they are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditResult {
    pub text: String,
    pub error: bool,
    /// The add form's fields were used up and should be emptied.
    pub clear_form: bool,
    pub organizations: Vec<(String, String)>,
}

type Edit = Result<String, String>;

fn status_text(readings: &[Reading], kind: RowKind, name: &str) -> String {
    let Some(r) = readings.iter().find(|r| r.kind == kind && r.name == name) else { return t().loading.to_string() };
    if let Some(err) = &r.err {
        return err.clone();
    }
    if let Some(data) = &r.codex {
        return data.status();
    }
    if let Some(wallet) = &r.wallet { return wallet.summary(); }
    if kind == RowKind::Zai {
        return r.zai.iter().map(|l| format!("{} {}", l.label, pct(l.pct))).collect::<Vec<_>>().join("  ");
    }
    let figure = |w: Option<crate::model::Window>| w.map_or("—".to_string(), |w| pct(w.pct));
    fill(t().status_line, &[&figure(r.five_hour), &figure(r.seven_day)])
}

// Only combine Claude credentials. Codex profiles have independent workspaces.
#[cfg(target_os = "macos")]
pub fn local_login<'a>(cfg: &Config, logins: &'a [String], kind: RowKind, name: &str) -> Option<&'a str> {
    let email = match kind {
        RowKind::Token => cfg.oauth_accounts.iter().find(|t| t.name == name)
            .map(|t| t.email.as_str()).filter(|e| !e.is_empty()).unwrap_or(name),
        RowKind::SessionKey => name,
        _ => return None,
    };
    logins.iter().find(|l| l.contains('@') && l.eq_ignore_ascii_case(email)).map(String::as_str)
}

/// Every account, in the order the window lists them: Claude Code logins, the hidden ones,
/// then accounts added by sessionKey and by token.
pub fn rows() -> Vec<AccountRow> {
    let cfg = config::load_config();
    let (readings, logins) = app::snapshot();
    let shadowed = app::shadowed();
    let row = |name: &str, kind, in_store, hidden| AccountRow {
        name: name.to_string(),
        kind,
        in_store,
        hidden,
        credits_session: String::new(),
        #[cfg(target_os = "macos")]
        display_name: name.into(),
        #[cfg(target_os = "macos")]
        local_login: None,
        #[cfg(target_os = "macos")]
        billing_identity: None,
        #[cfg(target_os = "macos")]
        meters: Vec::new(),
        status: if hidden {
            t().status_hidden.to_string()
        } else if matches!(kind, RowKind::Token | RowKind::SessionKey) && shadowed.contains(name) {
            t().status_same_as_login.to_string()
        } else {
            status_text(&readings, kind, name)
        },
    };
    let mut rows: Vec<AccountRow> = logins.iter().map(|n| row(n, RowKind::ClaudeCode, true, false)).collect();
    rows.extend(cfg.hidden_logins.iter().map(|n| row(n, RowKind::ClaudeCode, true, true)));
    for r in readings.iter().filter(|r| r.kind == RowKind::Codex && !cfg.hidden_codex.contains(&r.name)) {
        rows.push(row(&r.name, r.kind, false, false));
    }
    rows.extend(cfg.hidden_codex.iter().map(|n| row(n, RowKind::Codex, false, true)));
    let sessions = cfg.accounts.iter().filter(|a| !a.name.is_empty() && (a.keychain || !a.session_key.is_empty()));
    rows.extend(sessions.map(|a| row(&a.name, RowKind::SessionKey, a.keychain, false)));
    let tokens = cfg.oauth_accounts.iter().filter(|a| !a.name.is_empty() && (a.keychain || !a.token.is_empty()));
    rows.extend(tokens.map(|a| AccountRow {
        credits_session: a.credits_session.clone(),
        ..row(&a.name, RowKind::Token, a.keychain, false)
    }));
    rows.extend(cfg.api_accounts().map(|(provider, a)| row(&a.name, provider.kind(), a.keychain, false)));
    #[cfg(target_os = "macos")]
    for item in &mut rows {
        item.local_login = local_login(&cfg, &logins, item.kind, &item.name).map(str::to_owned);
        if let Some(r) = readings.iter().find(|r| r.name == item.name && r.kind == item.kind && r.last_seen.is_none()) {
            item.billing_identity = crate::billing::identity(r);
        } else if matches!(item.kind, RowKind::SessionKey | RowKind::Token) {
            item.billing_identity = Some(String::new());
        }
        if item.hidden || (item.editable() && shadowed.contains(&item.name)) {
            continue;
        }
        let Some(r) = readings.iter().find(|r| r.name == item.name && r.kind == item.kind && r.err.is_none()) else {
            continue;
        };
        if let Some(data) = &r.codex {
            item.display_name = data.label(&r.name);
            item.meters = data.account_meters();
        } else if r.kind == RowKind::Zai {
            item.meters = r.zai.iter().filter(|l| l.label != "MCP").map(|l| (l.label.into(), Some(l.pct))).collect();
        } else if r.five_hour.is_some() || r.seven_day.is_some() {
            item.meters = vec![("5h".into(), r.five_hour.map(|w| w.pct)), ("7d".into(), r.seven_day.map(|w| w.pct))];
        }
    }
    rows
}

/// A name another added account already has. Added accounts are told apart by name alone —
/// their keys are stored under it — but a Claude Code login is an account of another kind,
/// so a key added for the same account may carry the login's email.
fn is_taken(name: &str) -> bool {
    config::load_config().configured_names().iter().any(|n| n == name)
}

/// What checking a key found out about its account.
#[derive(Default)]
struct VerifiedKey {
    org_id: Option<String>,
    email: Option<String>,
}

/// The key remains in the window while the user selects an organization.
/// Revalidate the selected ID against the memberships on the next request.
#[derive(Default)]
struct OrgChoice {
    selected: String,
    options: Vec<(String, String)>,
}

impl OrgChoice {
    fn resolve(&mut self, orgs: Vec<(String, String)>) -> Edit {
        if orgs.is_empty() {
            return Err(t().shape_error.into());
        }
        if let Some((id, _)) = orgs.iter().find(|(id, _)| id == &self.selected || (self.selected.is_empty() && orgs.len() == 1)) {
            return Ok(id.clone());
        }
        self.options = orgs;
        Err(t().choose_org.into())
    }
}

/// Checks a key before anything is saved: a token must be able to read usage limits, a
/// sessionKey must lead to an organization.
fn verify(kind: KeyKind, key: &str, choice: &mut OrgChoice) -> Result<VerifiedKey, String> {
    if let KeyKind::Api(provider) = kind {
        provider.read("", key).map_err(|e| e.to_string())?;
        return Ok(VerifiedKey::default());
    }
    if key.starts_with("sk-or-") {
        return Err(fill(t().wrong_key_kind, &[t().type_session_key]));
    }
    if !is_oauth_token(key) {
        let org_id = choice.resolve(http::organizations(key).map_err(|e| e.to_string())?)?;
        return Ok(VerifiedKey { org_id: Some(org_id), email: None });
    }
    let usage = http::fetch_usage_for_token(key).map_err(|e| match e {
        FetchError::Status(code @ (401 | 403)) => fill(t().token_rejected, &[&code.to_string()]),
        other => other.to_string(),
    })?;
    if to_reading(RowKind::Token, "", Ok(usage)).err.is_some() {
        return Err(t().shape_error.to_string());
    }
    let email = Some(http::fetch_oauth_label(key)).filter(|email| !email.is_empty());
    Ok(VerifiedKey { org_id: None, email })
}

fn list_of(kind: KeyKind) -> &'static str {
    match kind {
        KeyKind::SessionKey => SESSION_LIST,
        KeyKind::Api(provider) => provider.list(),
        KeyKind::Token => TOKEN_LIST,
    }
}

fn key_field(kind: KeyKind) -> &'static str {
    match kind {
        KeyKind::SessionKey => "session_key",
        KeyKind::Api(_) | KeyKind::Token => "token",
    }
}

fn key_kind(kind: RowKind) -> KeyKind {
    if kind == RowKind::Vast {
        KeyKind::Api(Provider::Vast)
    } else if kind == RowKind::OpenRouter {
        KeyKind::Api(Provider::OpenRouter)
    } else if kind == RowKind::Zai {
        KeyKind::Api(Provider::Zai)
    } else if kind == RowKind::Token {
        KeyKind::Token
    } else {
        KeyKind::SessionKey
    }
}

fn save(edit: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>)) -> Result<(), String> {
    config::edit_config(edit).map_err(|e| fill(t().save_failed, &[&e.to_string()]))
}

/// Puts the key into the key store. Returns whether it is there: on macOS a failure is
/// final; elsewhere a system without a key store keeps the key in the config file, as the
/// file has always held it.
fn store_key(kind: KeyKind, name: &str, key: &str) -> Result<bool, String> {
    match secrets::store(&key_account(kind, name), key) {
        Ok(()) => Ok(true),
        Err(e) if cfg!(target_os = "macos") => Err(fill(t().keychain_failed, &[&e])),
        Err(_) => Ok(false),
    }
}

fn add(provider: Option<Provider>, raw_name: &str, raw_key: &str, choice: &mut OrgChoice) -> Edit {
    let (name, key) = (raw_name.trim(), raw_key.trim());
    if key.is_empty() {
        return Err(t().key_required.to_string());
    }
    let kind = if let Some(p) = provider { KeyKind::Api(p) } else if is_oauth_token(key) { KeyKind::Token } else { KeyKind::SessionKey };
    if kind != KeyKind::Token && name.is_empty() {
        return Err(t().name_required.to_string());
    }
    if !name.is_empty() && is_taken(name) {
        return Err(fill(t().account_exists, &[name]));
    }
    let found = verify(kind, key, choice)?;
    // A token's account is named by its email when no name was given.
    let name = match (name.is_empty(), &found.email) {
        (false, _) => name.to_string(),
        (true, Some(email)) if !is_taken(email) => email.clone(),
        (true, Some(email)) => return Err(fill(t().account_exists, &[email])),
        (true, None) => return Err(t().token_needs_name.to_string()),
    };
    let in_store = store_key(kind, &name, key)?;
    let mut entry = json!({ "name": name, key_field(kind): if in_store { "" } else { key } });
    if in_store {
        entry["keychain"] = json!(true);
    }
    if kind == KeyKind::SessionKey {
        entry["org_id"] = json!(found.org_id.unwrap_or_default());
    }
    // Tells the poll when this token belongs to the account Claude Code is signed into.
    if let Some(email) = found.email {
        entry["email"] = json!(email);
    }
    save(|doc| config::push_entry(doc, list_of(kind), entry))?;
    Ok(fill(t().msg_added, &[&name]))
}

/// Checks the new key the same way adding an account does, and only then replaces the old
/// one.
fn replace_key(name: &str, row_kind: RowKind, raw_key: &str, choice: &mut OrgChoice) -> Edit {
    let key = raw_key.trim();
    if key.is_empty() {
        return Err(t().key_required.to_string());
    }
    let kind = key_kind(row_kind);
    if !matches!(kind, KeyKind::Api(_)) && is_oauth_token(key) != (kind == KeyKind::Token) {
        let expected = if kind == KeyKind::Token { t().type_token } else { t().type_session_key };
        return Err(fill(t().wrong_key_kind, &[expected]));
    }
    let found = verify(kind, key, choice)?;
    let in_store = store_key(kind, name, key)?;
    save(|doc| {
        crate::billing::relink(doc, row_kind, name, None);
        config::edit_entry(doc, list_of(kind), name, |entry| {
            entry.insert(key_field(kind).into(), json!(if in_store { "" } else { key }));
            entry.insert("keychain".into(), json!(in_store));
            if let Some(org_id) = &found.org_id {
                entry.insert("org_id".into(), json!(org_id));
            }
            // The new key may be another account's: an email it cannot read must not stay
            // behind from the old one.
            if kind == KeyKind::Token {
                entry.remove("credits_session");
                match &found.email {
                    Some(email) => entry.insert("email".into(), json!(email)),
                    None => entry.remove("email"),
                };
            }
        });
        if kind == KeyKind::SessionKey {
            config::relink_credits(doc, name, None);
        }
    })?;
    app::drop_baseline(row_kind, name);
    Ok(fill(t().msg_key_replaced, &[name]))
}

/// Renames an added account, carrying its key and its state over to the new name.
fn rename(from: &str, row_kind: RowKind, raw_to: &str) -> Edit {
    let to = raw_to.trim();
    if to.is_empty() {
        return Err(t().name_required.to_string());
    }
    if is_taken(to) {
        return Err(fill(t().account_exists, &[to]));
    }
    let kind = key_kind(row_kind);
    let (old_key, new_key) = (key_account(kind, from), key_account(kind, to));
    let in_store = rows().iter().any(|r| r.name == from && r.kind == row_kind && r.in_store);
    if in_store {
        let key = secrets::read(&old_key).ok_or_else(|| t().key_missing.to_string())?;
        secrets::store(&new_key, &key).map_err(|e| fill(t().keychain_failed, &[&e]))?;
    }
    let saved = save(|doc| {
        crate::billing::relink(doc, row_kind, from, Some(to));
        config::edit_entry(doc, list_of(kind), from, |entry| {
            entry.insert("name".into(), json!(to));
        });
        if kind == KeyKind::SessionKey {
            config::relink_credits(doc, from, Some(to));
        }
    });
    if in_store {
        // Whichever name lost holds a copy of the key that nothing points at any more.
        secrets::delete(if saved.is_ok() { &old_key } else { &new_key });
    }
    saved?;
    app::rename_state(row_kind, from, to);
    Ok(fill(t().msg_renamed, &[to]))
}

fn remove(name: &str) -> Edit {
    save(|doc| {
        config::relink_credits(doc, name, None);
        crate::billing::relink(doc, RowKind::SessionKey, name, None);
        crate::billing::relink(doc, RowKind::Token, name, None);
        config::remove_entry(doc, SESSION_LIST, name);
        config::remove_entry(doc, TOKEN_LIST, name);
    })?;
    secrets::delete(&key_account(KeyKind::SessionKey, name));
    secrets::delete(&key_account(KeyKind::Token, name));
    app::forget(RowKind::SessionKey, name);
    app::forget(RowKind::Token, name);
    Ok(fill(t().msg_removed, &[name]))
}

fn add_codex(name: &str, home: &str) -> Edit {
    let name = name.trim();
    let path = std::path::Path::new(home.trim());
    if name.is_empty() || name == "CODEX_HOME" || !path.is_absolute() || !path.is_dir()
        || !(path.join("auth.json").is_file() || path.join("config.toml").is_file()) {
        return Err(t().codex_hint.into());
    }
    let mut cfg = config::load_config();
    cfg.hidden_codex.clear();
    let full = format!("Codex · {name}");
    if cfg.codex_profiles.contains_key(name) {
        return Err(t().codex_duplicate.into());
    }
    let canonical = path.canonicalize().map_err(|_| t().codex_hint)?;
    if crate::codex::profiles(&cfg).iter().any(|p| p.home.canonicalize().ok().as_ref() == Some(&canonical)) {
        return Err(t().codex_duplicate.into());
    }
    cfg.codex_profiles.insert(name.into(), path.to_owned());
    let profile = crate::codex::profiles(&cfg).into_iter().find(|p| p.name == full).ok_or(t().codex_duplicate)?;
    if let Some(err) = crate::codex::read(&profile).err {
        return Err(err);
    }
    save(|doc| config::set_field(doc, "codex_profiles", Some(json!(cfg.codex_profiles))))?;
    Ok(fill(t().msg_added, &[&full]))
}

/// Only detach the profile. Its files and login belong to the CLI.
fn remove_codex(name: &str) -> Edit {
    let alias = name.strip_prefix("Codex · ").ok_or(t().codex_hint)?;
    let mut cfg = config::load_config();
    cfg.codex_profiles.remove(alias).ok_or(t().codex_hint)?;
    cfg.hidden_codex.retain(|n| n != name);
    save(|doc| {
        config::set_field(doc, "codex_profiles", (!cfg.codex_profiles.is_empty()).then(|| json!(cfg.codex_profiles)));
        crate::billing::relink(doc, RowKind::Codex, name, None);
        config::set_field(doc, "hidden_codex", (!cfg.hidden_codex.is_empty()).then(|| json!(cfg.hidden_codex)));
    })?;
    app::forget(RowKind::Codex, name);
    Ok(fill(t().msg_removed, &[name]))
}

fn set_hidden(kind: RowKind, name: &str, hidden: bool) -> Edit {
    let cfg = config::load_config();
    let (field, names) = if kind == RowKind::Codex {
        ("hidden_codex", cfg.hidden_codex)
    } else {
        ("hidden_logins", cfg.hidden_logins)
    };
    let mut list: Vec<String> = names.into_iter().filter(|n| n != name).collect();
    if hidden {
        list.push(name.to_string());
    }
    save(|doc| config::set_field(doc, field, (!list.is_empty()).then(|| json!(list))))?;
    if hidden {
        app::forget(kind, name);
    }
    Ok(fill(if hidden { t().msg_hidden } else { t().msg_shown }, &[name]))
}

fn set_credits_session(name: &str, session: &str) -> Edit {
    let cfg = config::load_config();
    if !cfg.oauth_accounts.iter().any(|a| a.name == name)
        || (!session.is_empty() && !cfg.accounts.iter().any(|a| a.name == session && (a.keychain || !a.session_key.is_empty()))) {
        return Err(t().key_missing.into());
    }
    save(|doc| {
        config::edit_entry(doc, TOKEN_LIST, name, |entry| {
            config::set_field(entry, "credits_session", (!session.is_empty()).then(|| json!(session)));
        });
    })?;
    Ok(fill(t().credits_changed, &[name]))
}

pub fn apply(request: EditRequest) -> EditResult {
    let clear_form = matches!(request, EditRequest::Add { .. } | EditRequest::AddApi { .. } | EditRequest::AddCodex { .. });
    let mut choice = OrgChoice::default();
    let outcome = match &request {
        EditRequest::Billing { link, remove } => crate::billing::update(link.clone(), *remove).map(|_| {
            if t().code == "pl" { "Zaktualizowano powiązanie API." } else { "API link updated." }.into()
        }),
        EditRequest::SetCreditsSession { name, session } => set_credits_session(name, session),
        EditRequest::AddApi { provider, name, key } => add(Some(*provider), name, key, &mut choice),
        EditRequest::RemoveApi { provider, name } => save(|doc| config::remove_entry(doc, provider.list(), name)).map(|_| {
            secrets::delete(&key_account(KeyKind::Api(*provider), name));
            app::forget(provider.kind(), name);
            fill(t().msg_removed, &[name])
        }),
        EditRequest::AddCodex { name, home } => add_codex(name, home),
        EditRequest::RemoveCodex { name } => remove_codex(name),
        EditRequest::Add { name, key, org_id } => {
            choice.selected = org_id.clone();
            add(None, name, key, &mut choice)
        }
        EditRequest::Rename { name, kind, to } => rename(name, *kind, to),
        EditRequest::ReplaceKey { name, kind, key, org_id } => {
            choice.selected = org_id.clone();
            replace_key(name, *kind, key, &mut choice)
        }
        EditRequest::Remove { name } => remove(name),
        EditRequest::SetHidden { name, hidden } => set_hidden(RowKind::ClaudeCode, name, *hidden),
        EditRequest::SetCodexHidden { name, hidden } => set_hidden(RowKind::Codex, name, *hidden),
    };
    match outcome {
        Ok(text) => EditResult { text, error: false, clear_form, organizations: Vec::new() },
        Err(text) => EditResult { text, error: choice.options.is_empty(), clear_form: false, organizations: choice.options },
    }
}

/// Moves every key still written in plain text in the config into the key store and blanks
/// it in the file. An entry whose key cannot be stored stays as it is. Returns the config
/// as it now stands.
///
/// macOS only, where the native app has always done this. Elsewhere a hand-written key
/// stays in the file, which the claude-reset CLI reads too.
pub fn move_keys_to_store(cfg: Config) -> Config {
    if !cfg!(target_os = "macos") {
        return cfg;
    }
    let sessions = cfg.accounts.iter().filter(|a| !a.keychain && !a.name.is_empty() && !a.session_key.is_empty());
    let tokens = cfg.oauth_accounts.iter().filter(|a| !a.keychain && !a.name.is_empty() && !a.token.is_empty());
    let moved: Vec<(KeyKind, String)> = sessions
        .map(|a| (KeyKind::SessionKey, &a.name, &a.session_key))
        .chain(tokens.map(|a| (KeyKind::Token, &a.name, &a.token)))
        .chain(cfg.api_accounts().filter(|(_, a)| !a.keychain)
            .map(|(p, a)| (KeyKind::Api(p), &a.name, &a.token)))
        .filter(|(kind, name, key)| secrets::store(&key_account(*kind, name), key).is_ok())
        .map(|(kind, name, _)| (kind, name.clone()))
        .collect();
    if moved.is_empty() {
        return cfg;
    }
    let saved = config::edit_config(|doc| {
        for (kind, name) in &moved {
            config::edit_entry(doc, list_of(*kind), name, |entry| {
                entry.insert(key_field(*kind).into(), json!(""));
                entry.insert("keychain".into(), json!(true));
            });
        }
    });
    match saved {
        Ok(()) => config::load_config(),
        Err(_) => cfg,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn organization_choice_requires_a_current_membership() {
        let mut choice = OrgChoice::default();
        let orgs = vec![("a".into(), "Personal".into()), ("b".into(), "Team".into())];
        assert!(choice.resolve(orgs.clone()).is_err());
        assert_eq!(choice.options, orgs);
        choice.selected = "b".into();
        assert_eq!(choice.resolve(orgs.clone()).unwrap(), "b");
        assert!(choice.resolve(orgs[..1].to_vec()).is_err());
        assert_eq!(OrgChoice::default().resolve(orgs[..1].to_vec()).unwrap(), "a");
    }

    /// Walks an added account through every edit that needs no network. It writes to the
    /// config file and the key store, so it only runs when pointed at a scratch file and a
    /// key service of its own:
    /// `CLAUDE_RESET_BAR_CONFIG=<file> CLAUDE_RESET_BAR_KEY_SERVICE=<name> cargo test -- --ignored`
    #[test]
    #[ignore]
    fn edits_on_a_scratch_account() {
        assert!(std::env::var("CLAUDE_RESET_BAR_KEY_SERVICE").is_ok_and(|s| !s.is_empty()), "scratch service needed");
        assert!(std::env::var_os("CLAUDE_RESET_BAR_CONFIG").is_some(), "scratch config needed");
        let path = config::config_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{"slack_webhook_url":"https://x","oauth_accounts":[{"name":"plain","token":"sk-ant-oat01-scratch"}],"accounts":[]}"#,
        )
        .unwrap();

        // The plain-text key moves into the store and leaves the file.
        let cfg = move_keys_to_store(config::load_config());
        assert!(cfg.oauth_accounts[0].keychain && cfg.oauth_accounts[0].token.is_empty());
        assert_eq!(secrets::read("token:plain").as_deref(), Some("sk-ant-oat01-scratch"));

        // Renaming carries the key over and leaves nothing under the old name.
        let renamed = apply(EditRequest::Rename { name: "plain".into(), kind: RowKind::Token, to: " work ".into() });
        assert!(!renamed.error, "{}", renamed.text);
        assert_eq!(secrets::read("token:work").as_deref(), Some("sk-ant-oat01-scratch"));
        assert_eq!(secrets::read("token:plain"), None);
        assert_eq!(config::load_config().oauth_accounts[0].name, "work");

        // A taken name is refused, as is a key of the other kind — both before any request.
        assert!(apply(EditRequest::Rename { name: "work".into(), kind: RowKind::Token, to: "work".into() }).error);
        let wrong = EditRequest::ReplaceKey { org_id: String::new(), name: "work".into(), kind: RowKind::Token, key: "sk-ant-sid01-x".into() };
        assert!(apply(wrong).error);
        assert!(apply(EditRequest::Add { org_id: String::new(), name: "work".into(), key: "sk-ant-oat01-other".into() }).error);
        assert_eq!(secrets::read("token:work").as_deref(), Some("sk-ant-oat01-scratch"));

        // Hiding and showing a login only touches the list of hidden names.
        assert!(!apply(EditRequest::SetHidden { name: "a@b.c".into(), hidden: true }).error);
        assert_eq!(config::load_config().hidden_logins, ["a@b.c"]);
        assert!(!apply(EditRequest::SetHidden { name: "a@b.c".into(), hidden: false }).error);
        assert!(config::load_config().hidden_logins.is_empty());

        // A key may carry the name of a Claude Code login — the same account's email — even
        // while that login is hidden; only another added account's name is taken.
        assert!(!apply(EditRequest::SetHidden { name: "a@b.c".into(), hidden: true }).error);
        let twin = apply(EditRequest::Rename { name: "work".into(), kind: RowKind::Token, to: "a@b.c".into() });
        assert!(!twin.error, "{}", twin.text);
        assert_eq!(secrets::read("token:a@b.c").as_deref(), Some("sk-ant-oat01-scratch"));
        assert_eq!(config::load_config().hidden_logins, ["a@b.c"]);
        assert!(!apply(EditRequest::Rename { name: "a@b.c".into(), kind: RowKind::Token, to: "work".into() }).error);
        assert!(!apply(EditRequest::SetHidden { name: "a@b.c".into(), hidden: false }).error);

        // Removing takes the entry and its key, and keeps what this build does not model.
        assert!(!apply(EditRequest::Remove { name: "work".into() }).error);
        assert_eq!(secrets::read("token:work"), None);
        let left = std::fs::read_to_string(&path).unwrap();
        assert!(left.contains("slack_webhook_url") && !left.contains("work"), "{left}");
    }
}
