//! Polling and the state it keeps between polls. The worker thread is the only poller and
//! the only writer of the config file and the key store.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::Utc;
use rayon::prelude::*;

use crate::accounts::{self, EditRequest};
use crate::config::{self, Account, Config};
use crate::credentials::{claude_code_tokens, name_claude_code_logins, shadowed_accounts, Login};
use crate::format::{clock, pct};
use crate::http::{self, FetchError};
use crate::i18n::{self, fill, t, LANGUAGES};
use crate::model::{
    detect_reset, merge_stale, to_reading, AccountKey, Reading, RowKind, Stamp, UsageResponse, Window, WindowState,
};
use crate::secrets::{self, key_account, KeyKind};
use crate::view::{self, View};
use crate::window_host;

/// What the menu and the accounts window ask the worker to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Poll,
    OpenConfig,
    SetLanguage(usize),
    /// Which account the menu bar figure follows: `None` for the default, a kind only for
    /// an account (not for the most-used choice).
    SetMenuBarAccount(Option<(Option<RowKind>, String)>),
    /// Opens the accounts window, or brings it forward; optionally with the cursor in the
    /// form that adds an account.
    ShowAccounts { add_form: bool },
    /// An edit made in the accounts window.
    Edit(EditRequest),
}

/// Where the worker hands a finished view. The backend moves it onto its own thread.
pub type ViewSink = Box<dyn Fn(View) + Send>;

#[derive(Default)]
struct State {
    readings: Vec<Reading>,
    baselines: HashMap<AccountKey, HashMap<String, WindowState>>,
    fast_polled: HashMap<AccountKey, Stamp>,
    codex_identities: HashMap<String, String>,
    /// The names of the Claude Code logins seen on the last poll.
    claude_code_names: Vec<String>,
    /// The name each token was last shown under, for a poll where its email cannot be
    /// fetched.
    token_names: HashMap<String, String>,
    /// Claude Code logins that dropped out of reach, keyed by name, keeping their last
    /// reading so the row does not simply vanish. Memory only — a restart forgets them.
    stale: HashMap<String, Reading>,
    /// Added accounts left out of this poll because a Claude Code login shows the same
    /// account, by name.
    shadowed: HashSet<String>,
    /// Set once the first poll returns, so the menu can say "loading" until then.
    polled: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    f(guard.get_or_insert_with(State::default))
}

/// The readings on show and the names of the Claude Code logins among them.
pub fn snapshot() -> (Vec<Reading>, Vec<String>) {
    with_state(|s| (s.readings.clone(), s.claude_code_names.clone()))
}

/// The added accounts left out of the last poll as the same account as a Claude Code login.
pub fn shadowed() -> HashSet<String> {
    with_state(|s| s.shadowed.clone())
}

/// Forgets an account outright — a removed account should not linger as a snapshot. Only
/// that kind's state goes: a login of the same name stays.
pub fn forget(kind: RowKind, name: &str) {
    let key = (kind, name.to_string());
    with_state(|s| {
        s.readings.retain(|r| r.key() != key);
        s.baselines.remove(&key);
        s.fast_polled.remove(&key);
        if kind == RowKind::ClaudeCode {
            s.claude_code_names.retain(|n| n != name);
            s.stale.remove(name);
        } else if kind == RowKind::Codex {
            s.codex_identities.remove(name);
        } else {
            s.shadowed.remove(name);
        }
    })
}

/// Drops what is remembered about an account's limit windows. Its key may now belong to a
/// different account, so the old baseline cannot tell a reset from a switch.
pub fn drop_baseline(kind: RowKind, name: &str) {
    let key = (kind, name.to_string());
    with_state(|s| {
        s.baselines.remove(&key);
        s.fast_polled.remove(&key);
    })
}

/// Carries an added account's state over to its new name.
pub fn rename_state(kind: RowKind, from: &str, to: &str) {
    let (old, new) = ((kind, from.to_string()), (kind, to.to_string()));
    with_state(|s| {
        if let Some(reading) = s.readings.iter_mut().find(|r| r.key() == old) {
            reading.name = to.to_string();
        }
        if let Some(baseline) = s.baselines.remove(&old) {
            s.baselines.insert(new.clone(), baseline);
        }
        if let Some(done) = s.fast_polled.remove(&old) {
            s.fast_polled.insert(new, done);
        }
        if s.shadowed.remove(from) {
            s.shadowed.insert(to.to_string());
        }
    })
}

/// macOS: posted through osascript, which needs no notification entitlement and no
/// bundle of its own.
#[cfg(target_os = "macos")]
pub fn notify(title: &str, body: &str) -> Result<(), String> {
    let quoted = |text: &str| text.replace('\\', "").replace('"', "'");
    let script =
        format!("display notification \"{}\" with title \"{}\" sound name \"Glass\"", quoted(body), quoted(title));
    let status = std::process::Command::new("/usr/bin/osascript").args(["-e", &script]).status();
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("osascript: {status}")),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(not(target_os = "macos"))]
pub fn notify(title: &str, body: &str) -> Result<(), String> {
    notify_rust::Notification::new()
        .appname("Claude Reset Bar")
        .summary(title)
        .body(body)
        .show()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// A reset notification waiting to be sent once the state lock is released.
struct ResetNotice {
    title: String,
    body: String,
}

fn check_reset(state: &mut State, account: &AccountKey, key: &str, label: &str, w: Window, minutes: i64) -> Option<ResetNotice> {
    let name = &account.1;
    let windows = state.baselines.entry(account.clone()).or_default();
    let prev = windows.get(key).copied();
    let (fired, next) = detect_reset(prev, w.resets_at, w.pct);
    windows.insert(key.into(), next);
    // A one-hour (or shorter) model limit can reset without ever crossing
    // the usual hour of tolerance for timestamp jitter.
    let prev = prev.filter(|old| fired || (minutes <= 60 &&
        (w.resets_at - old.resets_at).num_seconds() >= minutes * 30))?;
    Some(ResetNotice {
        title: fill(t().reset_title, &[name.as_str()]),
        body: fill(t().reset_body, &[label, &pct(prev.utilization), &pct(w.pct), &clock(w.resets_at)]),
    })
}

/// Keep the baseline through transient failures, but never compare two users
/// who happened to sign into the same CLI profile.
fn codex_notices(state: &mut State, row: &Reading, data: &crate::codex::Details) -> Vec<ResetNotice> {
    let account = row.key();
    let previous = state.codex_identities.insert(row.name.clone(), data.identity.clone());
    if previous.as_ref() != Some(&data.identity) {
        state.baselines.remove(&account);
        state.fast_polled.remove(&account);
    }
    data.limits.iter().filter_map(|limit| {
        let w = limit.window?;
        check_reset(state, &account, &limit.key, &limit.label, w, limit.mins)
    }).collect()
}

/// Handles Claude Code logins that are gone — signed out, or swapped by /login. Their old
/// baseline describes a limit window that can no longer be followed, so it is dropped, and
/// the final reading is kept as a snapshot: resets_at does not move until the window
/// actually resets, so its countdown stays truthful even though nothing refreshes it.
fn retire(state: &mut State, names: &[String]) {
    for name in names {
        let snapshot = state
            .readings
            .iter()
            .find(|r| r.kind == RowKind::ClaudeCode && &r.name == name && r.err.is_none() && r.last_seen.is_none())
            .cloned();
        if let Some(mut reading) = snapshot {
            reading.last_seen = Some(Utc::now());
            state.stale.insert(name.clone(), reading);
        }
        let key = (RowKind::ClaudeCode, name.clone());
        state.baselines.remove(&key);
        state.fast_polled.remove(&key);
    }
}

/// One account to read this poll. Reading them is independent, so they run in parallel.
enum Job {
    Login(Login, String),
    Codex(crate::codex::Profile),
    Api { provider: crate::provider::Provider, name: String, key: String },
    Session(Account),
    Token { name: String, token: String },
    /// Known to fail before any request goes out: the account's key is not where the
    /// config says it is.
    Failed { kind: RowKind, name: String, error: String },
}

/// A job's reading, plus what it learned along the way.
struct Outcome {
    reading: Reading,
    /// An org_id discovered from the session key, to be written back.
    discovered_org: Option<(String, String)>,
    /// The API turned the request away for its rate, not for the key.
    rate_limited: bool,
}

fn outcome(kind: RowKind, name: &str, usage: Result<UsageResponse, FetchError>) -> Outcome {
    Outcome {
        rate_limited: matches!(usage, Err(FetchError::Status(429))),
        reading: to_reading(kind, name, usage.map_err(|e| e.to_string())),
        discovered_org: None,
    }
}

fn run_job(job: &Job) -> Outcome {
    match job {
        Job::Api { provider, name, key } => {
            let result = provider.read(name, key);
            Outcome {
                // Surface throttling instead of presenting a cached wallet as fresh.
                rate_limited: false,
                reading: result.unwrap_or_else(|e| Reading::failed(provider.kind(), name, e.to_string())),
                discovered_org: None,
            }
        }
        Job::Codex(profile) => Outcome {
            reading: crate::codex::read(profile), discovered_org: None, rate_limited: false,
        },
        Job::Login(login, org) => outcome(RowKind::ClaudeCode, &login.name, http::fetch_login_usage(&login.token, org)),
        Job::Token { name, token } => outcome(RowKind::Token, name, http::fetch_usage_for_token(token)),
        Job::Failed { kind, name, error } => outcome(*kind, name, Err(FetchError::Other(error.clone()))),
        Job::Session(account) => {
            let mut account = account.clone();
            let mut discovered_org = None;
            if account.org_id.is_empty() {
                match http::discover_org_id(&account.session_key) {
                    Ok(id) => {
                        discovered_org = Some((account.name.clone(), id.clone()));
                        account.org_id = id;
                    }
                    Err(e) => return outcome(RowKind::SessionKey, &account.name, Err(e)),
                }
            }
            let usage = http::fetch_usage_session(&account);
            Outcome { discovered_org, ..outcome(RowKind::SessionKey, &account.name, usage) }
        }
    }
}

/// The key of an added account: from the key store when the config says it is there,
/// from the config itself otherwise.
fn stored_key(in_store: bool, kind: KeyKind, name: &str, in_config: &str) -> Result<String, String> {
    if !in_store {
        return Ok(in_config.to_string());
    }
    secrets::read(&key_account(kind, name)).ok_or_else(|| t().key_missing.to_string())
}

/// The added accounts as (name, stored email) pairs, for `shadowed_accounts`. Anything not
/// filled in is the skeleton written by ensure_config.
fn added_accounts(cfg: &Config) -> Vec<(String, String)> {
    let sessions = cfg.accounts.iter().filter(|a| !a.name.is_empty() && (a.keychain || !a.session_key.is_empty()));
    let tokens = cfg.oauth_accounts.iter().filter(|a| !a.name.is_empty() && (a.keychain || !a.token.is_empty()));
    sessions
        .map(|a| (a.name.clone(), String::new()))
        .chain(tokens.map(|a| (a.name.clone(), a.email.clone())))
        .collect()
}

/// The jobs for the added accounts, leaving out the ones shadowed by a Claude Code login.
fn config_jobs(cfg: &Config, shadowed: &HashSet<String>) -> Vec<Job> {
    let failed = |kind, name: &str, error| Job::Failed { kind, name: name.to_string(), error };
    let polled = |name: &String| !name.is_empty() && !shadowed.contains(name);
    let mut jobs = Vec::new();
    // Anything not filled in is the skeleton written by ensure_config.
    for a in cfg.accounts.iter().filter(|a| polled(&a.name) && (a.keychain || !a.session_key.is_empty())) {
        jobs.push(match stored_key(a.keychain, KeyKind::SessionKey, &a.name, &a.session_key) {
            Ok(session_key) => Job::Session(Account { session_key, ..a.clone() }),
            Err(error) => failed(RowKind::SessionKey, &a.name, error),
        });
    }
    for a in cfg.oauth_accounts.iter().filter(|a| polled(&a.name) && (a.keychain || !a.token.is_empty())) {
        jobs.push(match stored_key(a.keychain, KeyKind::Token, &a.name, &a.token) {
            Ok(token) => Job::Token { name: a.name.clone(), token },
            Err(error) => failed(RowKind::Token, &a.name, error),
        });
    }
    for (provider, a) in cfg.api_accounts() {
        jobs.push(match stored_key(a.keychain, KeyKind::Api(provider), &a.name, &a.token) {
            Ok(key) => Job::Api { provider, name: a.name.clone(), key },
            Err(error) => failed(provider.kind(), &a.name, error),
        });
    }
    jobs
}

/// Pair by explicit session name only. Never infer that two accounts have the
/// same wallet from matching email addresses or a common organization.
pub(crate) fn link_credits(cfg: &Config, readings: &mut [Reading]) {
    for token in &cfg.oauth_accounts {
        let source = &token.credits_session;
        let amounts = if source.is_empty() {
            None
        } else {
            let mut matching = readings.iter().filter(|r| r.kind == RowKind::SessionKey && &r.name == source);
            let session = matching.next().filter(|_| matching.next().is_none());
            session.filter(|r| r.err.is_none() && r.last_seen.is_none())
                .and_then(|r| r.credits.as_ref()).filter(|c| c.has_amounts()).cloned()
        };
        for r in readings.iter_mut().filter(|r| r.kind == RowKind::Token && r.name == token.name) {
            r.credits_session = (!source.is_empty()).then(|| (source.clone(), amounts.clone()));
        }
    }
}

pub fn poll() {
    let cfg = accounts::move_keys_to_store(config::load_config());
    let hidden: HashSet<String> = cfg.hidden_logins.iter().cloned().collect();

    // Every Claude Code login — no configuration needed. The email is fetched on every poll
    // because /login swaps the account behind the same credentials, and the name keys the
    // state: without it a new account would be compared against the previous baseline.
    let tokens = claude_code_tokens();
    let (emails, orgs): (Vec<String>, Vec<String>) =
        tokens.par_iter().map(|token| http::fetch_oauth_profile(token)).unzip();

    // An added key for the account a visible login is on shows nothing the login does not.
    let visible_emails: Vec<String> = emails.iter().filter(|e| !e.is_empty() && !hidden.contains(*e)).cloned().collect();
    let mut shadowed = shadowed_accounts(&added_accounts(&cfg), &visible_emails);
    // A linked pair may cover a different workspace even when a Claude Code
    // login has the same email. Poll each member of the pair exactly once.
    for token in cfg.oauth_accounts.iter().filter(|t| !t.credits_session.is_empty()) {
        shadowed.remove(&token.name);
        shadowed.remove(&token.credits_session);
    }

    for link in &cfg.billing_links {
        if matches!(link.kind, RowKind::Token | RowKind::SessionKey) {
            shadowed.remove(&link.name);
        }
    }

    let logins = with_state(|state| {
        let logins =
            name_claude_code_logins(&tokens, &emails, &state.token_names, &state.claude_code_names, &hidden);
        state.token_names = logins.iter().map(|l| (l.token.clone(), l.name.clone())).collect();
        let current: Vec<String> = logins.iter().map(|l| l.name.clone()).collect();
        let gone: Vec<String> =
            state.claude_code_names.iter().filter(|n| !current.contains(n)).cloned().collect();
        retire(state, &gone);
        state.claude_code_names = current;
        // A shadowed account's baseline would be stale by the time it comes back.
        for name in &shadowed {
            for kind in [RowKind::SessionKey, RowKind::Token] {
                state.baselines.remove(&(kind, name.clone()));
                state.fast_polled.remove(&(kind, name.clone()));
            }
        }
        state.shadowed = shadowed.clone();
        logins
    });

    // Isolated from one another: an expired key on one account must not block the others.
    // The indexed collect keeps the rows in their display order.
    let jobs: Vec<Job> = logins.into_iter().map(|login| {
        let org = tokens.iter().position(|t| t == &login.token).map(|i| orgs[i].clone()).unwrap_or_default();
        Job::Login(login, org)
    }).chain(config_jobs(&cfg, &shadowed))
        .chain(crate::codex::profiles(&cfg).into_iter().map(Job::Codex)).collect();
    let outcomes: Vec<Outcome> = jobs.par_iter().map(run_job).collect();

    // Written one at a time, after the parallel part: two accounts must not race on the file.
    for (name, org_id) in outcomes.iter().filter_map(|o| o.discovered_org.as_ref()) {
        if let Err(e) = config::save_org_id(name, org_id) {
            eprintln!("could not save org_id for {name}: {e}");
        }
    }

    let notices = with_state(|state| {
        let mut out: Vec<Reading> = outcomes
            .into_iter()
            .map(|o| {
                // Rate limited: the last reading is minutes old at most and resets_at has
                // not moved, so it stays on show until the next poll gets through.
                let last = state.readings.iter().find(|r| r.key() == o.reading.key());
                match last.filter(|r| o.rate_limited && r.err.is_none() && r.last_seen.is_none()) {
                    Some(last) => last.clone(),
                    None => o.reading,
                }
            })
            .collect();
        link_credits(&cfg, &mut out);
        // A stale account that came back within reach — signed into again, or added by
        // key — is live now, so its snapshot is discarded for good.
        for r in out.iter().filter(|r| !matches!(r.kind, RowKind::Codex | RowKind::Zai | RowKind::Vast | RowKind::OpenRouter)) {
            state.stale.remove(&r.name);
        }
        for old in state.readings.iter().filter(|r| r.kind == RowKind::Codex) {
            if !out.iter().any(|r| r.kind == RowKind::Codex && r.name == old.name) {
                state.codex_identities.remove(&old.name);
                state.baselines.remove(&old.key());
                state.fast_polled.remove(&old.key());
            }
        }
        let mut notices = Vec::new();
        for r in out.iter().filter(|r| r.err.is_none()) {
            if let Some(data) = &r.codex {
                notices.extend(codex_notices(state, r, data));
                continue;
            }
            if let Some(w) = r.five_hour {
                notices.extend(check_reset(state, &r.key(), "five_hour", t().five_hour_window, w, 300));
            }
            if let Some(w) = r.seven_day {
                notices.extend(check_reset(state, &r.key(), "seven_day", t().seven_day_window, w, 10080));
            }
        }
        state.readings = merge_stale(out, &state.stale);
        state.polled = true;
        notices
    });
    for notice in notices {
        if let Err(e) = notify(&notice.title, &notice.body) {
            eprintln!("the notification did not get through: {e}");
        }
    }
}

/// A remembered reset time has passed, so a poll is due straight away instead of after the
/// interval. Each resets_at value triggers this exactly once — otherwise an account whose
/// API keeps returning a stale past date would be polled every minute forever.
fn reset_is_due() -> bool {
    with_state(|state| {
        let now = Utc::now();
        for r in &state.readings {
            let due = match &r.codex {
                Some(data) => data.limits.iter().filter_map(|l| l.window)
                    .filter(|w| w.resets_at <= now).max_by_key(|w| w.resets_at),
                None => r.headline(),
            };
            let Some(headline) = due else { continue };
            if r.err.is_some() || r.last_seen.is_some() || headline.resets_at > now {
                continue;
            }
            if state.fast_polled.get(&r.key()) == Some(&headline.resets_at) {
                continue;
            }
            state.fast_polled.insert(r.key(), headline.resets_at);
            return true;
        }
        false
    })
}

// Keep credentials and their billing links independent in storage and polling.
// Fold only the presentation, including the menu-bar selector.
#[cfg(target_os = "macos")]
fn combine_logins(readings: &mut Vec<Reading>, cfg: &Config, logins: &[String]) -> HashMap<AccountKey, String> {
    let mut folded = HashMap::new();
    for extra in readings.clone() {
        let Some(name) = accounts::local_login(cfg, logins, extra.kind, &extra.name) else { continue };
        let Some(login) = readings.iter_mut().find(|r| r.kind == RowKind::ClaudeCode &&
            r.name == name && r.last_seen.is_none()) else { continue };
        if extra.last_seen.is_some() { continue; }
        folded.insert(extra.key(), name.to_owned());
        if login.err.is_some() && extra.err.is_none() {
            *login = Reading { name: name.to_owned(), kind: RowKind::ClaudeCode, ..extra };
        } else if extra.credits_session.is_some() {
            login.credits_session = extra.credits_session;
        }
    }
    readings.retain(|r| !folded.contains_key(&r.key()));
    folded
}

pub fn render() -> View {
    let (readings, logins, polled) =
        with_state(|s| (s.readings.clone(), s.claude_code_names.clone(), s.polled));
    let cfg = config::load_config();
    let choice_kind = RowKind::from_config_value(&cfg.menu_bar_account_kind);
    #[cfg(not(target_os = "macos"))]
    return view::render(&readings, &logins, polled, &cfg.menu_bar_account, choice_kind);
    #[cfg(target_os = "macos")]
    {
        let mut visible = readings.clone();
        let folded = combine_logins(&mut visible, &cfg, &logins);
        let selected = choice_kind.and_then(|kind| folded.get(&(kind, cfg.menu_bar_account.clone())));
        let (choice, kind) = selected.map(|s| (s, Some(RowKind::ClaudeCode)))
            .unwrap_or((&cfg.menu_bar_account, choice_kind));
        let mut view = view::render(&visible, &logins, polled, choice, kind);
        for (r, card) in visible.iter().zip(&mut view.cards) {
            let ids: Vec<_> = cfg.billing_links.iter().filter(|link| {
                link.matches(r) || (r.kind == RowKind::ClaudeCode && r.last_seen.is_none()
                    && folded.get(&(link.kind, link.name.clone())) == Some(&r.name)
                    && readings.iter().any(|original| link.matches(original)))
            }).map(|link| &link.id).collect();
            card["billing"] = serde_json::json!(ids);
        }
        view
    }
}

fn report(what: &str, result: std::io::Result<()>) {
    if let Err(e) = result {
        eprintln!("could not {what}: {e}");
    }
}

/// The worker: polls on the interval and on request, and re-renders every minute. Polling
/// the API is infrequent because limits move slowly; the frequent tick only recomputes
/// countdowns from the cached resets_at so the menu never goes stale.
pub fn run_worker(commands: Receiver<Command>, show: ViewSink) {
    let minutes = config::load_config().check_interval_minutes;
    let api_interval = Duration::from_secs(60 * if minutes < 1 { 15 } else { minutes as u64 });
    let ui_interval = Duration::from_secs(60);

    // Everything on screen follows the state: the tray, and the accounts window if open.
    let refresh = |show: &ViewSink| {
        show(render());
        window_host::show_rows(accounts::rows());
    };
    let poll_and_refresh = |show: &ViewSink| {
        poll();
        refresh(show);
    };
    poll_and_refresh(&show);
    let mut next_api = Instant::now() + api_interval;
    let mut next_ui = Instant::now() + ui_interval;

    loop {
        let wait = next_api.min(next_ui).saturating_duration_since(Instant::now());
        match commands.recv_timeout(wait) {
            Ok(Command::Poll) => poll_and_refresh(&show),
            Ok(Command::OpenConfig) => {
                report("create the config file", config::ensure_config());
                config::open_in_editor(&config::config_path());
            }
            Ok(Command::SetLanguage(index)) => {
                let Some(language) = LANGUAGES.get(index) else { continue };
                i18n::set_language(language.code);
                report("save the language", config::save_language(language.code));
                refresh(&show);
            }
            Ok(Command::SetMenuBarAccount(choice)) => {
                let saved = config::edit_config(|doc| {
                    let kind = choice.as_ref().and_then(|(kind, _)| *kind).map(|k| k.config_value().into());
                    config::set_field(doc, "menu_bar_account", choice.as_ref().map(|(_, name)| name.as_str().into()));
                    config::set_field(doc, "menu_bar_account_kind", kind);
                });
                report("save the menu bar account", saved);
                refresh(&show);
            }
            Ok(Command::ShowAccounts { add_form }) => window_host::open(add_form, accounts::rows()),
            Ok(Command::Edit(request)) => {
                #[cfg(target_os = "macos")]
                let prior = match &request {
                    accounts::EditRequest::Billing { remove: true, .. } | accounts::EditRequest::Remove { .. }
                    | accounts::EditRequest::RemoveCodex { .. } | accounts::EditRequest::ReplaceKey { .. } =>
                        config::load_config().billing_links,
                    _ => Vec::new(),
                };
                #[cfg(target_os = "macos")]
                let connect = match &request {
                    accounts::EditRequest::Billing { link, remove: false } => Some(link.id.clone()),
                    _ => None,
                };
                #[cfg(target_os = "macos")]
                let cached_billing = match &request {
                    accounts::EditRequest::Billing { link, remove } => {
                        matches!(link.kind, RowKind::ClaudeCode | RowKind::Codex)
                            || (!*remove && !shadowed().contains(&link.name))
                    }
                    _ => false,
                };
                let result = accounts::apply(request);
                let changed = !result.error && result.organizations.is_empty();
                window_host::show_result(result);
                if changed {
                    #[cfg(target_os = "macos")]
                    {
                        let after = std::fs::read_to_string(config::config_path()).ok()
                            .and_then(|raw| serde_json::from_str::<Config>(raw.trim_start_matches('\u{feff}')).ok())
                            .map(|cfg| cfg.billing_links).unwrap_or_else(|| prior.clone());
                        for old in prior.iter().filter(|l| l.id.len() == 36 && !after.iter().any(|a| a.id == l.id)) {
                            crate::panel::billing_action(&old.id, true);
                        }
                        if cached_billing || connect.is_some() {
                            refresh(&show);
                        }
                        if let Some(key) = connect {
                            crate::panel::billing_action(&key, false);
                        }
                        if cached_billing {
                            continue;
                        }
                    }
                    poll_and_refresh(&show);
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                if now >= next_api {
                    next_api = now + api_interval;
                    poll_and_refresh(&show);
                }
                if now >= next_ui {
                    next_ui = now + ui_interval;
                    refresh(&show);
                    if reset_is_due() {
                        poll_and_refresh(&show);
                    }
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub fn check_login_cards() {
    let cfg = config::parse_config(r#"{"oauth_accounts":[{"name":"work","email":"USER@example.com"}]}"#);
    let name = "user@example.com".to_owned();
    let mut readings = vec![
        Reading { kind: RowKind::ClaudeCode, name: name.clone(), ..Default::default() },
        Reading { kind: RowKind::Token, name: "work".into(), credits_session: Some(("web".into(), None)), ..Default::default() },
        Reading { kind: RowKind::Codex, name: name.clone(), ..Default::default() },
        Reading { kind: RowKind::SessionKey, name: "other@example.com".into(), ..Default::default() },
    ];
    let folded = combine_logins(&mut readings, &cfg, std::slice::from_ref(&name));
    assert_eq!(folded.len(), 1);
    assert_eq!(folded[&(RowKind::Token, "work".into())], name);
    assert_eq!(readings.len(), 3);
    assert!(readings[0].credits_session.is_some());
    assert!(crate::panel::card(&readings[0], &name)["signedIn"] == true);
    assert!(accounts::local_login(&cfg, &[], RowKind::Token, "work").is_none());
}

#[cfg(test)]
mod codex_tests {
    use super::*;
    #[test]
    fn hourly_model_reset() {
        let mut state = State::default();
        let key = (RowKind::Codex, "Codex".into());
        let mut check = |seconds| {
            let w = Window { pct: 1.0, resets_at: Stamp::from_timestamp(seconds, 0).unwrap() };
            check_reset(&mut state, &key, "spark/60", "Spark 1h", w, 60)
        };
        assert!(check(1900000000).is_none());
        assert!(check(1900000001).is_none());
        assert!(check(1900003600).is_some());
    }

    #[test]
    fn resets_are_per_bucket_and_per_login() {
        let mut state = State::default();
        let mut notices = |account: &str, reset: i64| {
            let payload = serde_json::json!({
                "accountId":account,
                "rateLimits":{"primary":{"usedPercent":5,"resetsAt":reset}},
                "rateLimitsByLimitId":{"spark":{"primary":{"usedPercent":55,"resetsAt":1900010000}}}
            });
            let row = crate::codex::parse("Codex", &serde_json::Value::Null, &payload).unwrap();
            codex_notices(&mut state, &row, row.codex.as_ref().unwrap())
        };
        assert!(notices("first", 1900000000).is_empty());
        assert_eq!(notices("first", 1900018000).len(), 1);
        assert!(notices("first", 1900018000).is_empty());
        assert!(notices("second", 1900036000).is_empty());
    }
}
