//! The usage payload, the reading the menu shows, and the pure logic between the two.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Duration, TimeZone, Utc};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::i18n::t;

pub type Stamp = DateTime<Utc>;

/// Reads a field that is missing, null or of the wrong type as its default. A hand-edited
/// config with one bad value — a number written as a string — must cost that value only,
/// not every account in the file.
pub fn lenient<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + DeserializeOwned,
{
    Ok(T::deserialize(Value::deserialize(d)?).unwrap_or_default())
}

/// Reads a list the same way, entry by entry: one that cannot be read is left out and the
/// rest are kept.
pub fn lenient_list<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let entries: Vec<Value> = lenient(d)?;
    Ok(entries.into_iter().filter_map(|entry| T::deserialize(entry).ok()).collect())
}

pub fn parse_iso(s: &str) -> Option<Stamp> {
    DateTime::parse_from_rfc3339(s).ok().map(|t| t.with_timezone(&Utc))
}

// Every field is optional. The API has already moved one reading out of its dedicated
// field once (the per-model caps), and a null arriving where a number used to be must be
// told apart from a real zero so the other shape can be read instead.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct UsageWindow {
    #[serde(default)]
    pub utilization: Option<f64>,
    #[serde(default)]
    pub resets_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ScopeModel {
    #[serde(default, deserialize_with = "lenient")]
    pub display_name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Scope {
    #[serde(default)]
    pub model: Option<ScopeModel>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct UsageLimit {
    #[serde(default, deserialize_with = "lenient")]
    pub kind: String,
    #[serde(default, deserialize_with = "lenient")]
    pub group: String,
    #[serde(default)]
    pub percent: Option<f64>,
    #[serde(default, deserialize_with = "lenient")]
    pub is_active: bool,
    #[serde(default)]
    pub resets_at: Option<String>,
    // Set on a "weekly_scoped" entry: the weekly cap that applies to one model only.
    // This is where per-model limits are reported now; the seven_day_opus and
    // seven_day_sonnet fields come back null.
    #[serde(default)]
    pub scope: Option<Scope>,
}

impl UsageLimit {
    /// A weekly limit scoped to one model.
    pub fn scoped(model: &str, percent: f64, resets_at: Option<String>) -> Self {
        UsageLimit {
            kind: "weekly_scoped".into(),
            group: "weekly".into(),
            percent: Some(percent),
            resets_at,
            scope: Some(Scope { model: Some(ScopeModel { display_name: model.into() }) }),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct UsageResponse {
    #[serde(default)]
    pub five_hour: Option<UsageWindow>,
    #[serde(default)]
    pub seven_day: Option<UsageWindow>,
    #[serde(default)]
    pub seven_day_opus: Option<UsageWindow>,
    #[serde(default)]
    pub seven_day_sonnet: Option<UsageWindow>,
    #[serde(default, deserialize_with = "lenient_list")]
    pub limits: Vec<UsageLimit>,
    // The limit resets the account holds. Only sent when the request asks for it. Kept
    // raw: the block is undocumented, and one that has changed shape should cost its own
    // lines, not the account's whole reading.
    #[serde(default)]
    pub cedar_ember: Option<Value>,
    // The account's usage credits: the money it can spend once the plan's limits run out.
    // Kept raw for the same reason as cedar_ember.
    #[serde(default)]
    pub spend: Option<Value>,
    // Older organization usage responses report minor units here.
    #[serde(default)]
    pub extra_usage: Option<Value>,
    // The same credits as the inference headers report them, for a token the usage
    // endpoint refuses: whether they can be spent, never how much there is.
    #[serde(skip)]
    pub header_credits: Option<Credits>,
    #[serde(skip)]
    pub prepaid_balance: Option<Money>,
}

/// An amount of money as the API sends it: in minor units, with the number of decimals.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Money {
    pub minor: i64,
    pub currency: String,
    pub exponent: u32,
}

impl Money {
    /// Reads `{"amount_minor":1234,"currency":"EUR","exponent":2}`, also when it sits one
    /// level down under "money" as the cap does.
    pub fn from_value(v: Option<&Value>) -> Option<Money> {
        let v = v?;
        let v = v.get("money").filter(|m| m.is_object()).unwrap_or(v);
        Some(Money {
            minor: v.get("amount_minor")?.as_i64().or_else(|| v.get("amount_minor")?.as_str()?.parse().ok())?,
            currency: v.get("currency").and_then(Value::as_str).unwrap_or_default().to_string(),
            exponent: v.get("exponent").and_then(Value::as_u64).unwrap_or(2).min(6) as u32,
        })
    }
}

/// An account's usage credits.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Credits {
    /// Whether usage past the plan's limits is paid from the credits right now.
    pub enabled: bool,
    pub status_unknown: bool,
    /// Why not, in the API's words ("out_of_credits", "org_level_disabled", ...).
    pub disabled_reason: String,
    /// An explicit balance, independent of extra-usage status and monthly caps.
    pub balance: Option<Money>,
    /// Spent this month, and the monthly cap.
    pub spent: Option<Money>,
    pub limit: Option<Money>,
}

impl Credits {
    pub fn has_amounts(&self) -> bool {
        self.balance.is_some() || self.spent.is_some() || self.limit.is_some()
    }
}

/// Older extra_usage payloads report the monthly cap and spending in cents.
/// Never manufacture a wallet balance by subtracting one from the other.
fn legacy_credits(block: Option<&Value>) -> Option<Credits> {
    let b = block.filter(|b| b.is_object())?;
    let amount = |key: &str| -> Option<Money> {
        let v = b.get(key)?;
        let minor = v.as_i64().or_else(|| v.as_str()?.parse().ok())?;
        Some(Money { minor, currency: b["currency"].as_str().unwrap_or_default().into(), exponent: 2 })
    };
    let enabled = b["is_enabled"].as_bool();
    let credits = Credits {
        enabled: enabled.unwrap_or(false),
        status_unknown: enabled.is_none(),
        spent: amount("used_credits"),
        limit: amount("monthly_limit"),
        ..Default::default()
    };
    (enabled.is_some() || credits.has_amounts()).then_some(credits)
}

/// Reads the usage endpoint's "spend" block. None when it is missing or says nothing.
pub fn credits_from_spend(block: Option<&Value>) -> Option<Credits> {
    let b = block.filter(|b| b.is_object())?;
    let credits = Credits {
        enabled: b.get("enabled").and_then(Value::as_bool).unwrap_or(false),
        status_unknown: !b["enabled"].is_boolean() && b["disabled_reason"].as_str().unwrap_or_default().is_empty(),
        disabled_reason: b.get("disabled_reason").and_then(Value::as_str).unwrap_or_default().to_string(),
        balance: Money::from_value(b.get("balance")),
        spent: Money::from_value(b.get("used")),
        limit: Money::from_value(b.get("limit")).or_else(|| Money::from_value(b.get("cap"))),
    };
    (!credits.status_unknown || credits.has_amounts()).then_some(credits)
}

/// How many resets of one kind an account still holds. `kind` is "full", "session", or a
/// model's name in lower case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetCount {
    pub kind: String,
    pub count: i64,
}

/// Names a reset from the limits it clears. One that clears the weekly limit is a full
/// reset, whatever else it clears with it; one for the 5-hour window alone is a session
/// reset; anything else clears one model's weekly cap and carries that model's name.
pub fn reset_kind(clears: &[String]) -> String {
    let has = |name: &str| clears.iter().any(|c| c == name);
    if has("seven_day") {
        return "full".into();
    }
    if has("five_hour") {
        return "session".into();
    }
    match clears.first().map(String::as_str) {
        None => String::new(),
        // The models billed against the plan beyond its base allowance — today that is Fable.
        Some("seven_day_overage_included") => "fable".into(),
        Some(first) => first.strip_prefix("seven_day_").unwrap_or(first).to_string(),
    }
}

#[derive(Deserialize)]
struct Grant {
    #[serde(default, deserialize_with = "lenient")]
    clears: Vec<String>,
    #[serde(default, deserialize_with = "lenient")]
    resets_left: i64,
    #[serde(default)]
    ends_at: Option<String>,
}

/// Adds up the resets still to be used per kind: the full one first, then the rest by
/// name. A grant that is spent or past its end date counts for nothing, and a malformed
/// one is skipped on its own.
pub fn reset_counts(block: Option<&Value>, now: Stamp) -> Vec<ResetCount> {
    let grants = match block.and_then(|b| b.get("grants")).and_then(Value::as_array) {
        Some(g) => g,
        None => return Vec::new(),
    };
    let mut totals: BTreeMap<String, i64> = BTreeMap::new();
    for raw in grants {
        let Ok(grant) = Grant::deserialize(raw) else { continue };
        let kind = reset_kind(&grant.clears);
        if kind.is_empty() || grant.resets_left <= 0 {
            continue;
        }
        if let Some(end) = grant.ends_at.as_deref().and_then(parse_iso) {
            if end <= now {
                continue;
            }
        }
        *totals.entry(kind).or_insert(0) += grant.resets_left;
    }
    let rank = |kind: &str| match kind {
        "full" => 0,
        "session" => 1,
        _ => 2,
    };
    let mut out: Vec<ResetCount> =
        totals.into_iter().map(|(kind, count)| ResetCount { kind, count }).collect();
    out.sort_by(|a, b| rank(&a.kind).cmp(&rank(&b.kind)).then_with(|| a.kind.cmp(&b.kind)));
    out
}

/// One limit window: how much of it is used and when it starts over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub pct: f64,
    pub resets_at: Stamp,
}

/// A weekly cap that applies to a single model.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelWindow {
    pub label: String,
    pub pct: f64,
}

/// Where an account comes from. Together with the name it identifies the account: a key
/// added to the app may carry the same name as a Claude Code login — the same email — and
/// still be an account of its own, with its own state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RowKind {
    #[default]
    ClaudeCode,
    Codex,
    Zai,
    Vast,
    OpenRouter,
    SessionKey,
    Token,
}

impl RowKind {
    /// The value `menu_bar_account_kind` stores.
    pub fn config_value(self) -> &'static str {
        match self {
            RowKind::ClaudeCode => "claude_code",
            RowKind::Vast => "vast",
            RowKind::OpenRouter => "openrouter",
            RowKind::Zai => "zai",
            RowKind::Codex => "codex",
            RowKind::SessionKey => "session_key",
            RowKind::Token => "token",
        }
    }

    pub fn from_config_value(value: &str) -> Option<Self> {
        [RowKind::ClaudeCode, RowKind::Codex, RowKind::Vast, RowKind::OpenRouter, RowKind::Zai, RowKind::SessionKey, RowKind::Token].into_iter().find(|k| k.config_value() == value)
    }

    pub fn type_text(self) -> &'static str {
        match self {
            RowKind::ClaudeCode => t().type_claude_code,
            RowKind::Vast => "Vast.ai",
            RowKind::OpenRouter => "OpenRouter",
            RowKind::Zai => "Z.ai Coding Plan",
            RowKind::Codex => "Codex",
            RowKind::SessionKey => t().type_session_key,
            RowKind::Token => t().type_token,
        }
    }
}

/// What the state kept between polls is keyed by.
pub type AccountKey = (RowKind, String);

#[derive(Debug, Clone, Default)]
pub struct Reading {
    pub name: String,
    pub kind: RowKind,
    // None when the API reports no such window. A 5-hour window only exists while one is
    // running, and since 2026-11 the API answers an idle one with "five_hour": null and no
    // session entry in limits[] at all, so its absence is a normal state, not an error.
    pub five_hour: Option<Window>,
    pub seven_day: Option<Window>,
    pub models: Vec<ModelWindow>,
    pub wallet: Option<crate::provider::Wallet>,
    pub zai: Vec<crate::zai::Limit>,
    pub codex: Option<crate::codex::Details>,
    pub resets: Vec<ResetCount>,
    pub credits: Option<Credits>,
    /// Explicitly paired session and the amounts it returned on this poll.
    /// Kept separate so stale session values cannot overwrite token status.
    pub credits_session: Option<(String, Option<Credits>)>,
    pub active: bool,
    pub err: Option<String>,
    // None for a live account. Set when the account can no longer be polled — Claude Code
    // was signed into a different one — and the row becomes a read-only snapshot of the
    // final reading.
    pub last_seen: Option<Stamp>,
}

impl Reading {
    pub fn failed(kind: RowKind, name: &str, err: impl Into<String>) -> Self {
        Reading { name: name.to_string(), kind, err: Some(err.into()), ..Default::default() }
    }

    /// The window that limits you right now: the fuller of the two. A spent weekly limit
    /// blocks the account however empty the 5-hour window is.
    pub fn headline(&self) -> Option<Window> {
        match (self.five_hour, self.seven_day) {
            (None, week) => week,
            (session, None) => session,
            (Some(session), Some(week)) => Some(if week.pct > session.pct { week } else { session }),
        }
    }

    /// The window the menu bar figure shows: the weekly limit, or the 5-hour window when
    /// the API reports no weekly one.
    pub fn bar_figure(&self) -> Option<(f64, Option<Stamp>)> {
        if self.kind == RowKind::Zai {
            return self.zai.iter().rev().find(|l| l.label != "MCP").map(|l| (l.pct, l.window.map(|w| w.resets_at)));
        }
        if let Some(data) = &self.codex {
            return data.figure();
        }
        self.seven_day.or(self.five_hour).map(|w| (w.pct, Some(w.resets_at)))
    }

    pub fn key(&self) -> AccountKey {
        (self.kind, self.name.clone())
    }

    fn is_live(&self) -> bool {
        self.err.is_none() && self.last_seen.is_none() && self.bar_figure().is_some()
    }
}

/// Returns one window as the menu needs it, taken from whichever shape carried it this
/// time. The API reports each reading twice: as a dedicated five_hour / seven_day object
/// and as an entry in limits[] with the same percentage and reset time. It has already
/// retired one of those shapes once, so neither is treated as the one that must be there.
/// A window is only lost when both come back empty.
pub fn window_reading(w: Option<&UsageWindow>, limits: &[UsageLimit], kind: &str) -> Option<Window> {
    let mut pct = w.and_then(|w| w.utilization);
    let mut stamp = w.and_then(|w| w.resets_at.clone());
    if let Some(limit) = limits.iter().find(|l| l.kind == kind) {
        pct = pct.or(limit.percent);
        stamp = stamp.or_else(|| limit.resets_at.clone());
    }
    Some(Window { pct: pct?, resets_at: parse_iso(&stamp?)? })
}

pub fn to_reading(kind: RowKind, name: &str, usage: Result<UsageResponse, String>) -> Reading {
    to_reading_at(kind, name, usage, Utc::now())
}

pub fn to_reading_at(kind: RowKind, name: &str, usage: Result<UsageResponse, String>, now: Stamp) -> Reading {
    let u = match usage {
        Ok(u) => u,
        Err(e) => return Reading::failed(kind, name, e),
    };
    // Each window is optional; the account only counts as unreadable when neither the
    // 5-hour nor the 7-day window can be found anywhere.
    let mut r = Reading {
        name: name.to_string(),
        kind,
        five_hour: window_reading(u.five_hour.as_ref(), &u.limits, "session"),
        seven_day: window_reading(u.seven_day.as_ref(), &u.limits, "weekly_all"),
        ..Default::default()
    };
    r.credits = credits_from_spend(u.spend.as_ref())
        .or_else(|| legacy_credits(u.extra_usage.as_ref()))
        .or(u.header_credits);
    if let Some(balance) = u.prepaid_balance {
        let c = r.credits.get_or_insert_with(|| Credits { status_unknown: true, ..Default::default() });
        c.balance = Some(balance);
    }
    // A session used solely for credit amounts can lack quota windows.
    if r.five_hour.is_none() && r.seven_day.is_none()
        && !(kind == RowKind::SessionKey && r.credits.as_ref().is_some_and(Credits::has_amounts)) {
        return Reading::failed(kind, name, t().shape_error);
    }
    r.resets = reset_counts(u.cedar_ember.as_ref(), now);
    // Per-model weekly caps arrive two ways depending on the account. The dedicated fields
    // are the older shape and now usually null; the scoped entries in limits[] are the
    // current one, and reading them means new model tiers appear without a code change.
    let mut seen = HashSet::new();
    let mut add_model = |models: &mut Vec<ModelWindow>, label: &str, pct: f64| {
        if !label.is_empty() && seen.insert(label.to_string()) {
            models.push(ModelWindow { label: label.to_string(), pct });
        }
    };
    if let Some(pct) = u.seven_day_opus.as_ref().and_then(|w| w.utilization) {
        add_model(&mut r.models, "Opus", pct);
    }
    if let Some(pct) = u.seven_day_sonnet.as_ref().and_then(|w| w.utilization) {
        add_model(&mut r.models, "Sonnet", pct);
    }
    // The first session entry says whether a window is running.
    r.active = u.limits.iter().find(|l| l.group == "session" || l.kind == "session").is_some_and(|l| l.is_active);
    for l in &u.limits {
        if l.group == "weekly" {
            if let (Some(model), Some(pct)) = (l.scope.as_ref().and_then(|s| s.model.as_ref()), l.percent) {
                add_model(&mut r.models, &model.display_name, pct);
            }
        }
    }
    r.models.sort_by(|a, b| a.label.cmp(&b.label));
    r
}

// ─── Reset detection (pure logic, no I/O) ─────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowState {
    pub resets_at: Stamp,
    pub utilization: f64,
}

/// Reports whether a reset just happened and returns the baseline to persist. The first
/// reading only records a baseline — it never fires.
///
/// A real reset pushes resets_at forward by 5 hours or 7 days. A 1-hour threshold ignores
/// minor timestamp jitter from the API while still catching every legitimate reset.
pub fn detect_reset(prev: Option<WindowState>, resets_at: Stamp, utilization: f64) -> (bool, WindowState) {
    let fresh = WindowState { resets_at, utilization };
    let Some(prev) = prev else { return (false, fresh) };
    let fired = resets_at - prev.resets_at > Duration::hours(1);
    // The API occasionally returns the epoch (1970) for resets_at. Storing that as the
    // baseline would make the next valid timestamp look like a ~56-year jump and fire a
    // bogus alert, so an implausible timestamp is discarded.
    if resets_at < Utc.with_ymd_and_hms(2020, 1, 1, 0, 0, 0).unwrap() {
        return (fired, prev);
    }
    (fired, fresh)
}

/// Appends snapshots of unreachable accounts after the live rows, skipping any name a live
/// row already covers — whatever its kind: once Claude Code is signed into another account,
/// a key added for the old one takes over from the old login's snapshot. Sorted by name so
/// the menu keeps a stable order.
pub fn merge_stale(mut live: Vec<Reading>, stale: &HashMap<String, Reading>) -> Vec<Reading> {
    let covered: HashSet<String> = live.iter().filter(|r| !matches!(r.kind, RowKind::Codex | RowKind::Zai | RowKind::Vast | RowKind::OpenRouter)).map(|r| r.name.clone()).collect();
    let mut names: Vec<&String> = stale.keys().filter(|n| !covered.contains(*n)).collect();
    names.sort();
    live.extend(names.into_iter().map(|n| stale[n].clone()));
    live
}

/// The menu_bar_account value that makes the tray follow the fullest account.
pub const MOST_USED_CHOICE: &str = "*most-used";

/// Picks the reading the tray figure follows. By default that is the account signed into
/// Claude Code. A chosen account wins while it has a live reading; otherwise, and when no
/// Claude Code login is readable either, the account with the fullest weekly limit stands
/// in, so the figure
/// never goes blank while some account can be read. A choice saved without a kind — by an
/// older build — matches by name alone.
pub fn menu_bar_reading<'a>(
    choice: &str,
    choice_kind: Option<RowKind>,
    claude_code: &[String],
    rs: &'a [Reading],
) -> Option<&'a Reading> {
    let live = |name: &str, kind: Option<RowKind>| {
        rs.iter().find(|r| r.name == name && kind.is_none_or(|k| r.kind == k) && r.is_live())
    };
    let pct = |r: &Reading| r.bar_figure().map_or(0.0, |w| w.0);
    let mut most_used: Option<&Reading> = None;
    for r in rs.iter().filter(|r| r.is_live()) {
        if most_used.map_or(true, |m| pct(r) > pct(m)) {
            most_used = Some(r);
        }
    }
    let wallet = rs.iter().filter(|r| r.wallet.is_some() && r.err.is_none() && r.last_seen.is_none());
    if choice == MOST_USED_CHOICE {
        return most_used.or_else(|| wallet.into_iter().next());
    }
    // A chosen key that is left out as the login's account gives way to the login of its
    // name — the same account.
    if !choice.is_empty() {
        if let Some(r) = wallet.clone().find(|r| r.name == choice && choice_kind.is_none_or(|k| k == r.kind)) {
            return Some(r);
        }
        if let Some(r) = live(choice, choice_kind).or_else(|| live(choice, None)) {
            return Some(r);
        }
    }
    claude_code.iter().find_map(|name| live(name, Some(RowKind::ClaudeCode))).or(most_used).or_else(|| wallet.into_iter().next())
}
