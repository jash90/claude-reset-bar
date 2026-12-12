//! The part of the self-check that covers what comes back over HTTP: limits read from
//! response headers, error messages, and the strings the accounts window shows.

use std::collections::HashMap;

use chrono::{TimeZone, Utc};

use crate::format::{credits_line, money};
use crate::http::{api_error_message, model_is_refused, usage_from_headers, FetchError};
use crate::i18n::{fill, set_language, t, LANGUAGES};
use crate::model::{to_reading, Money, Reading, RowKind, UsageResponse};
use crate::view::reading_lines;
use crate::secrets::{key_account, KeyKind};
use crate::selfcheck::{check, headers};

pub fn header_readings() {
    // Limits read from inference headers — the route for setup-token tokens, which the usage
    // endpoint refuses. Values are the ones a real response carried.
    let weekly = headers(&[
        ("anthropic-ratelimit-unified-7d-utilization", "0.16"),
        ("anthropic-ratelimit-unified-7d-reset", "1794092400"),
    ]);
    let usage = usage_from_headers(&weekly, "");
    check(usage.is_some(), "limit headers yield a reading");
    let reading = to_reading(RowKind::Token, "acc", usage.ok_or_else(String::new));
    check(
        reading.err.is_none() && reading.seven_day.is_some_and(|w| (w.pct - 16.0).abs() < 1e-9),
        "the fraction becomes a percentage",
    );
    check(
        reading.seven_day.map(|w| w.resets_at) == Utc.timestamp_opt(1794092400, 0).single(),
        "the reset time is carried",
    );
    check(reading.five_hour.is_none(), "no 5-hour header, no 5-hour window");
    check(
        usage_from_headers(&headers(&[("content-type", "application/json")]), "").is_none(),
        "no limit headers, no reading",
    );

    // A request to a model with a weekly cap of its own reports that cap as a second weekly
    // claim. Headers are the ones a real response to such a request carried.
    let scoped = headers(&[
        ("anthropic-ratelimit-unified-7d-utilization", "0.24"),
        ("anthropic-ratelimit-unified-7d-reset", "1794704400"),
        ("anthropic-ratelimit-unified-7d-status", "allowed"),
        ("anthropic-ratelimit-unified-7d_oi-utilization", "0.21"),
        ("anthropic-ratelimit-unified-7d_oi-reset", "1794704400"),
        ("anthropic-ratelimit-unified-7d_oi-status", "allowed"),
        ("anthropic-ratelimit-unified-reset", "1794704400"),
    ]);
    let reading = to_reading(RowKind::Token, "acc", usage_from_headers(&scoped, "Fable").ok_or_else(String::new));
    check(
        reading.seven_day.is_some_and(|w| (w.pct - 24.0).abs() < 1e-9),
        "the scoped claim is not taken for the weekly window",
    );
    check(
        reading.models.len() == 1 && reading.models[0].label == "Fable" && (reading.models[0].pct - 21.0).abs() < 1e-9,
        "the scoped claim becomes the model's weekly cap",
    );
    let unscoped = to_reading(RowKind::Token, "acc", usage_from_headers(&scoped, "").ok_or_else(String::new));
    check(unscoped.models.is_empty(), "a probe to a model without a cap of its own names no model");

    check(
        model_is_refused(&FetchError::Status(404)) && model_is_refused(&FetchError::Status(403)),
        "an account without the capped model is remembered",
    );
    check(
        !model_is_refused(&FetchError::Status(529))
            && !model_is_refused(&FetchError::Status(429))
            && !model_is_refused(&FetchError::Other("x".into())),
        "a passing failure does not hide the model's cap for a day",
    );
    check(
        FetchError::Status(403).to_string() == fill(t().auth_rejected, &["403"])
            && FetchError::Status(429).to_string() == t().rate_limited
            && FetchError::Status(500).to_string() == "HTTP 500",
        "status errors keep the messages they had",
    );
    check(
        api_error_message(r#"{"error":{"type":"x","message":"Rate limited. Please try again later."}}"#)
            == "Rate limited. Please try again later."
            && api_error_message("{\n  \"oops\": 1\n}") == r#"{ "oops": 1 }"#,
        "an error response is shown by its own message, or on one line",
    );
    check(
        key_account(KeyKind::SessionKey, "a") == "sessionKey:a" && key_account(KeyKind::Token, "a") == "token:a",
        "keys are filed under the names the native app used",
    );
    let fractional: HashMap<String, String> = [
        ("anthropic-ratelimit-unified-5h-utilization", "0.5"),
        ("anthropic-ratelimit-unified-5h-reset", "1794000000.5"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let five_hour = usage_from_headers(&fractional, "").and_then(|u| u.five_hour);
    check(
        five_hour.as_ref().is_some_and(|w| w.utilization == Some(50.0) && w.resets_at.is_some()),
        "a reset header with a fraction of a second still gives the window",
    );
    for s in LANGUAGES.iter() {
        let filled = [s.msg_added, s.msg_key_replaced, s.msg_removed, s.msg_renamed, s.msg_hidden, s.msg_shown];
        check(
            s.status_line.matches("{}").count() == 2
                && s.wrong_key_kind.matches("{}").count() == 1
                && filled.iter().chain(&[s.token_rejected, s.keychain_failed, s.account_exists]).all(|m| m.contains("{}"))
                && [s.manage_accounts, s.confirm_remove, s.key_in_keychain, s.edit_hint, s.key_missing]
                    .iter()
                    .all(|m| !m.is_empty()),
            "the accounts window has its strings in every language",
        );
    }
}

fn read_payload(raw: &str) -> Reading {
    to_reading(RowKind::ClaudeCode, "acc", serde_json::from_str::<UsageResponse>(raw).map_err(|e| e.to_string()))
}

/// Usage credits: read with their amounts from the usage endpoint's "spend" block, and as a
/// state alone from the inference headers.
pub fn credits() {
    set_language("en");
    linked_session();
    // The block as a real response carried it, for an account whose credits ran out.
    let ran_out = read_payload(
        r#"{"seven_day":{"utilization":57,"resets_at":"2026-12-05T23:00:00+00:00"},
          "spend":{"used":{"amount_minor":0,"currency":"EUR","exponent":2},
                   "limit":{"amount_minor":4000,"currency":"EUR","exponent":2},
                   "percent":0,"severity":"normal","enabled":false,"disabled_reason":"out_of_credits",
                   "cap":{"money":{"amount_minor":4000,"currency":"EUR","exponent":2},"credits":null},
                   "balance":null,"auto_reload":null}}"#,
    );
    check(ran_out.err.is_none(), "a payload with a spend block decodes");
    let credits = ran_out.credits.clone().unwrap_or_default();
    check(!credits.enabled && credits.balance.is_none(), "credits that ran out are off, with no balance");
    check(credits.limit == Some(Money { minor: 4000, currency: "EUR".into(), exponent: 2 }), "the monthly cap is read");
    check(credits_line(&credits).is_some_and(|s| s.contains("balance unavailable") && s.contains("€40.00")), "credits that ran out say so");
    check(reading_lines(&[ran_out]).iter().any(|l| l.contains("credits  balance unavailable")), "the menu shows the credits");

    let mut usage: UsageResponse = serde_json::from_value(serde_json::json!({
        "spend":{"enabled":false,"disabled_reason":"out_of_credits","balance":null,
                 "limit":{"amount_minor":4000,"currency":"EUR"}}
    })).unwrap();
    usage.prepaid_balance = crate::http::prepaid_money(&serde_json::json!({
        "balance":{"money":{"amount_minor":4244,"currency":"EUR","exponent":2}},
        "amount":4000,"currency":"EUR"
    }));
    let session = to_reading(RowKind::SessionKey, "web", Ok(usage));
    let line = credits_line(session.credits.as_ref().unwrap()).unwrap();
    check(line.contains("€42.44 left") && line.contains("€40.00") && !line.contains("unavailable"),
        "prepaid balance overrides quota status without replacing the cap");
    for amount in [-1, 0, 123] {
        let doc = serde_json::json!({"amount":amount,"currency":"USD"});
        check(crate::http::prepaid_money(&doc).unwrap().minor == amount, "signed prepaid cents");
    }
    check(crate::http::prepaid_money(&serde_json::json!({"amount":42})).is_none(), "require explicit currency");
    let live = read_payload(
        r#"{"seven_day":{"utilization":5,"resets_at":"2026-12-05T23:00:00+00:00"},
          "spend":{"used":{"amount_minor":310,"currency":"EUR","exponent":2},
                   "limit":{"amount_minor":4000,"currency":"EUR","exponent":2},
                   "enabled":true,"disabled_reason":null,
                   "balance":{"amount_minor":1234,"currency":"EUR","exponent":2}}}"#,
    );
    let live = live.credits.unwrap_or_default();
    check(
        credits_line(&live).as_deref() == Some("   credits  €12.34 left · €3.10 of €40.00 spent this month"),
        "the balance and the month's spend are shown",
    );
    set_language("pl");
    check(
        credits_line(&live).as_deref() == Some("   kredyty  zostało 12,34 € · wydano 3,10 € z 40,00 € w tym miesiącu"),
        "amounts are written the Polish way",
    );
    set_language("en");
    check(
        money(&Money { minor: 1205, currency: "CHF".into(), exponent: 2 }) == "12.05 CHF"
            && money(&Money { minor: 7, currency: "USD".into(), exponent: 0 }) == "$7",
        "a currency without a symbol follows the number by its code",
    );
    let week = r#""seven_day":{"utilization":5,"resets_at":"2026-12-05T23:00:00+00:00"}"#;
    check(read_payload(&format!("{{{week}}}")).credits.is_none(), "no spend block, no credits line");
    let odd = read_payload(&format!(r#"{{{week},"spend":"soon"}}"#));
    check(odd.err.is_none() && odd.credits.is_none(), "an unreadable spend block does not cost the reading");

    // Headers a real response to a setup-token token carried: a state, never an amount.
    let probed = |status: &str, reason: &str| {
        let h = headers(&[
            ("anthropic-ratelimit-unified-7d-utilization", "0.56"),
            ("anthropic-ratelimit-unified-7d-reset", "1796511600"),
            ("anthropic-ratelimit-unified-overage-status", status),
            ("anthropic-ratelimit-unified-overage-disabled-reason", reason),
        ]);
        let reading = to_reading(RowKind::Token, "acc", usage_from_headers(&h, "").ok_or_else(String::new));
        reading.credits.as_ref().and_then(credits_line).unwrap_or_default()
    };
    check(probed("rejected", "out_of_credits") == "   credits  balance unavailable", "headers: out of credits");
    check(
        probed("rejected", "org_level_disabled") == "   credits  turned off for the organization",
        "headers: turned off for the organization",
    );
    check(probed("rejected", "something_new") == "   credits  off", "headers: an unknown reason reads as off");
    check(probed("allowed", "") == "   credits  on", "headers: on, amount unknown");
    let bare = headers(&[("anthropic-ratelimit-unified-7d-utilization", "0.5")]);
    check(usage_from_headers(&bare, "").is_some_and(|u| u.header_credits.is_none()), "no overage header, no credits");
    for s in LANGUAGES.iter() {
        let words = [s.credits_on, s.credits_out, s.credits_org_off, s.credits_off, s.decimal_separator];
        check(
            [s.credits_line, s.credits_left].iter().all(|m| m.matches("{}").count() == 1)
                && s.credits_spent.matches("{}").count() == 2
                && words.iter().all(|m| !m.is_empty()),
            "the credits strings exist in every language",
        );
    }
}

fn linked_session() {
    use crate::{app::link_credits, config, http};
    let raw = r#"{"oauth_accounts":[{"name":"work","credits_session":"web"}]}"#;
    let cfg = config::parse_config(raw);
    let mut doc: serde_json::Map<String, serde_json::Value> = serde_json::from_str(raw).unwrap();
    config::relink_credits(&mut doc, "web", Some("new"));
    check(doc["oauth_accounts"][0]["credits_session"] == "new", "renaming a session keeps its links");
    config::relink_credits(&mut doc, "new", None);
    check(doc["oauth_accounts"][0].get("credits_session").is_none(), "deleting a session removes links");
    let payload: UsageResponse = serde_json::from_str(r#"{
        "spend":{"balance":{"money":{"amount_minor":"1234","currency":"EUR"}}}
    }"#).unwrap();
    let session = to_reading(RowKind::SessionKey, "web", Ok(payload));
    check(session.err.is_none() && session.seven_day.is_none(), "a session may supply credit amounts alone");
    let headers = headers(&[
        ("anthropic-ratelimit-unified-7d-utilization", "0.56"),
        ("anthropic-ratelimit-unified-7d-reset", "1796511600"),
        ("anthropic-ratelimit-unified-overage-status", "rejected"),
        ("anthropic-ratelimit-unified-overage-disabled-reason", "org_level_disabled"),
    ]);
    let token = to_reading(RowKind::Token, "work", Ok(usage_from_headers(&headers, "").unwrap()));
    let mut rows = [token, session];
    check(!reading_lines(&rows[..1]).join(" ").contains("12.34"), "no automatic account association");
    link_credits(&cfg, &mut rows);
    let lines = reading_lines(&rows[..1]).join(" ");
    check(lines.contains("€12.34 left · via web") && lines.contains("turned off for the organization")
        && lines.contains("56%"), "session adds amounts without overwriting token status or limits");
    rows[1] = Reading::failed(RowKind::SessionKey, "web", "expired");
    link_credits(&cfg, &mut rows);
    let lines = reading_lines(&rows[..1]).join(" ");
    check(!lines.contains("12.34") && lines.contains("unavailable from web") && lines.contains("56%"),
        "failed session drops linked amounts and preserves token limits");
    let legacy: UsageResponse = serde_json::from_str(r#"{
        "extra_usage":{"is_enabled":true,"monthly_limit":100000,"used_credits":45710}
    }"#).unwrap();
    let legacy = to_reading(RowKind::SessionKey, "web", Ok(legacy)).credits.unwrap();
    check(legacy.balance.is_none() && credits_line(&legacy).unwrap().contains("457.10 of 1000.00"),
        "legacy credit spending is distinct from a cash balance");
    let invalid = config::Account { org_id: "../other".into(), ..Default::default() };
    check(matches!(http::fetch_usage_session(&invalid), Err(FetchError::Other(e)) if e == t().org_id_needed),
        "unsafe organization paths are rejected before networking");
    check(matches!(http::organizations("sk-ant-api01-scratch"), Err(FetchError::Other(e)) if e == t().session_key_invalid),
        "API keys cannot be used as cookies");
}
