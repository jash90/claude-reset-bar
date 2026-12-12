//! The native panel only receives presentation data. Login details stay in the worker.
use crate::app::{Command, ViewSink};
use crate::format::{clock, credits_line, pct, remaining_until, reset_line, time_of_day};
use crate::i18n::{fill, t, LANGUAGES};
use crate::icon::{draw_icon, encode_png, tray_color, ICON_SIZE};
use crate::model::{Reading, RowKind, Window};
use crate::view::View;
use serde_json::{json, Value};
use std::ffi::{c_char, CStr, CString};
use std::sync::{mpsc::Sender, OnceLock};

static SENDER: OnceLock<Sender<Command>> = OnceLock::new();
extern "C" {
    fn billing_check(js: *const c_char) -> i32;
    fn panel_connect(identifier: *const c_char);
    fn billing_clear(identifier: *const c_char);
    fn panel_run(callback: extern "C" fn(i32, *const c_char), js: *const c_char, seconds: f64);
    fn panel_update(data: *const u8, size: usize, icon: *const u8, icon_size: usize);
}

pub fn check_claude_api() -> i32 {
    let script = CString::new(include_str!("../macos/balance.js")).unwrap();
    unsafe { billing_check(script.as_ptr()) }
}

pub fn billing_action(id: &str, clear: bool) {
    if let Ok(key) = CString::new(id) {
        // Both functions copy the identifier before returning to the worker.
        unsafe {
            if clear { billing_clear(key.as_ptr()); } else { panel_connect(key.as_ptr()); }
        }
    }
}

fn meter(label: &str, used: Option<f64>, w: Option<Window>) -> Value {
    json!({
        "name": label, "used": used, "percent": used.map(pct).unwrap_or_else(||"—".into()),
        "reset": w.map(|w|format!("{} · {}",remaining_until(w.resets_at),clock(w.resets_at))).unwrap_or_default()
    })
}

pub fn card(r: &Reading, label: &str) -> Value {
    let mut bars = Vec::new();
    let mut notes = Vec::new();
    if let Some(error) = &r.err {
        notes.push(error.clone());
    } else if let Some(wallet) = &r.wallet {
        notes.extend(wallet.lines());
        if let Some(used) = wallet.percent() {
            bars.push(meter(if t().code == "pl" { "Klucz" } else { "Key" }, Some(used), None));
        }
    } else if r.kind == RowKind::Zai {
        bars.extend(r.zai.iter().map(|l| meter(l.label, Some(l.pct), l.window)));
    } else if let Some(data) = &r.codex {
        for limit in &data.limits {
            bars.push(meter(&limit.label, Some(limit.pct), limit.window));
        }
        notes.extend(data.lines().into_iter().skip(data.limits.len()));
    } else {
        if r.five_hour.is_some() || r.seven_day.is_some() {
            for (name, w) in [("5h", r.five_hour), ("7d", r.seven_day)] {
                bars.push(meter(name, w.map(|v| v.pct), w));
            }
        }
        for model in &r.models {
            bars.push(meter(&model.label, Some(model.pct), None));
        }
        for reset in &r.resets {
            notes.push(reset_line(reset.count, &reset.kind));
        }
        notes.extend(r.credits.as_ref().and_then(credits_line));
        if let Some((source, credits)) = &r.credits_session {
            notes.push(
                credits
                    .as_ref()
                    .and_then(credits_line)
                    .map(|s| s + &fill(t().credits_source_note, &[source]))
                    .unwrap_or_else(|| fill(t().credits_session_missing, &[source])),
            );
        }
    }
    let codex = r.kind == RowKind::Codex;
    let title = if matches!(r.kind, RowKind::Vast | RowKind::OpenRouter) { &r.name } else if codex {
        label.strip_prefix("Codex · ").unwrap_or(label)
    } else {
        label
    };
    let mut detail = r.kind.type_text().to_owned();
    if let Some(seen) = r.last_seen {
        detail += &fill(t().last_seen, &[&time_of_day(seen)]);
    }
    let signed_in = r.last_seen.is_none() && (r.kind == RowKind::ClaudeCode && r.name.contains('@')
        || codex && r.codex.is_some());
    json!({"title":title,"signedIn":signed_in,"kind":r.kind,"codex":codex,"zai":r.kind == RowKind::Zai,"detail":detail,"error":r.err.is_some(),"bars":bars,
           "notes":notes.iter().map(|v|v.trim()).collect::<Vec<_>>()})
}

fn send_view(v: View) {
    let choices: Vec<_> = v
        .menu_bar_choices
        .iter()
        .map(|item| {
            json!({
                "title": item.label,"checked":item.checked,"choice":item.value
            })
        })
        .collect();
    let data = json!({
        "billing":crate::config::load_config().billing_links.into_iter()
            .filter(|l| crate::billing::valid_id(l.kind, &l.id)).collect::<Vec<_>>(),
        "cards":v.cards, "empty":v.lines.first(), "title":v.title,"pl":t().code=="pl",
        "refresh":v.refresh_now,"manage":v.manage_accounts,"add":v.add_account,"config":v.open_config,
        "quit":v.quit,"language":v.language,"languages":LANGUAGES.iter().map(|s|s.name).collect::<Vec<_>>(),
        "languageIndex":v.language_index,"menu":v.menu_bar_shows,"choices":choices
    })
    .to_string();
    let png = encode_png(&draw_icon(v.percent, tray_color()), ICON_SIZE, ICON_SIZE);
    // AppKit copies both buffers before scheduling its UI update.
    unsafe { panel_update(data.as_ptr(), data.len(), png.as_ptr(), png.len()) }
}

extern "C" fn action(code: i32, value: *const c_char) {
    let command = match code {
        0 => Command::Poll,
        1 | 2 => Command::ShowAccounts { add_form: code == 2 },
        3 => Command::OpenConfig,
        4 => {
            crate::window_host::close();
            return;
        }
        5 if !value.is_null() => {
            // The string belongs to the menu item, and is only borrowed for this call.
            let bytes = unsafe { CStr::from_ptr(value) }.to_bytes();
            let Ok(choice) = serde_json::from_slice(bytes) else {
                return;
            };
            Command::SetMenuBarAccount(choice)
        }
        i if (10..10 + LANGUAGES.len() as i32).contains(&i) => Command::SetLanguage((i - 10) as usize),
        _ => return,
    };
    if let Some(sender) = SENDER.get() {
        let _ = sender.send(command);
    }
}

pub fn run(commands: Sender<Command>, start: impl FnOnce(ViewSink)) -> ! {
    let _ = SENDER.set(commands);
    let minutes = crate::config::load_config().check_interval_minutes;
    let script = CString::new(include_str!("../macos/balance.js")).unwrap();
    send_view(crate::app::render());
    start(Box::new(send_view));
    // The main event loop owns the status item and WebKit for the process lifetime.
    unsafe {
        panel_run(
            action,
            script.as_ptr(),
            if minutes < 1 { 900. } else { minutes as f64 * 60. },
        )
    };
    std::process::exit(0)
}
