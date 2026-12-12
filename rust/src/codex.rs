//! Read a ChatGPT login through the local Codex app-server stdio protocol.
//! Authentication and any token rotation stay with the user's Codex CLI.
use crate::config::{home_file, Config};
use crate::format::{bar, pct, window_line};
use crate::i18n::{fill, t};
use crate::model::{Reading, RowKind, Window};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub struct Profile {
    pub name: String,
    pub home: PathBuf,
    binary: Option<PathBuf>,
}

// GUI launches frequently lack the user's shell PATH. Resolve npm's native
// executable too, so no shell, Node runtime or background wrapper is needed.
fn executable(dir: &Path) -> Option<PathBuf> {
    let file = if cfg!(windows) { "codex.exe" } else { "codex" };
    let bin = dir.join(file);
    let npm = if cfg!(windows) {
        dir.join("node_modules/@openai/codex")
    } else {
        bin.canonicalize().ok()?.parent()?.parent()?.to_owned()
    };
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(windows) {
        "win32"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    let vendor = npm.join(format!("node_modules/@openai/codex-{os}-{arch}/vendor"));
    for entry in std::fs::read_dir(vendor).into_iter().flatten().flatten() {
        for path in [
            entry.path().join("bin").join(file),
            entry.path().join("codex").join(file),
        ] {
            if path.is_file() {
                return Some(path);
            }
        }
    }
    bin.is_file().then_some(bin)
}

fn binary(cfg: &Config) -> Option<PathBuf> {
    if !cfg.codex_binary.as_os_str().is_empty() {
        return cfg.codex_binary.is_absolute().then(|| cfg.codex_binary.clone());
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<_> = std::env::split_paths(&path).filter(|p| p.is_absolute()).collect();
    dirs.extend([home_file(&[".local", "bin"]), home_file(&[".cargo", "bin"])]);
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("npm"));
    }
    #[cfg(unix)]
    {
        dirs.extend([PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin")]);
        for base in [home_file(&[".config", "nvm"]), home_file(&[".nvm"])] {
            let mut versions: Vec<_> = std::fs::read_dir(base.join("versions/node"))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path().join("bin"))
                .collect();
            versions.sort();
            dirs.extend(versions.into_iter().rev());
        }
    }
    #[cfg(target_os = "macos")]
    dirs.push("/Applications/Codex.app/Contents/Resources".into());
    dirs.iter().find_map(|dir| executable(dir))
}

pub fn profiles(cfg: &Config) -> Vec<Profile> {
    let default = home_file(&[".codex"]);
    let mut homes = Vec::new();
    if default.join("auth.json").is_file() || default.join("config.toml").is_file() {
        homes.push(("Codex".to_owned(), default.clone()));
    }
    if let Some(env) = std::env::var_os("CODEX_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p != &default)
    {
        homes.push(("Codex · CODEX_HOME".into(), env));
    }
    homes.extend(
        cfg.codex_profiles
            .iter()
            .filter(|(k, _)| !k.is_empty() && *k != "CODEX_HOME")
            .map(|(alias, path)| (format!("Codex · {alias}"), path.clone())),
    );
    if homes.is_empty() {
        return Vec::new();
    }
    let binary = binary(cfg);
    let mut seen = std::collections::HashSet::new();
    homes
        .into_iter()
        .filter(|(name, home)| {
            seen.insert(home.canonicalize().unwrap_or_else(|_| home.clone())) && !cfg.hidden_codex.contains(name)
        })
        .map(|(name, home)| Profile {
            name,
            home,
            binary: binary.clone(),
        })
        .collect()
}

fn rpc(
    input: &mut impl Write,
    output: &mut impl BufRead,
    id: u32,
    method: &str,
    params: Value,
) -> Result<Value, &'static str> {
    let error = t().codex_error;
    writeln!(input, "{}", json!({"id":id,"method":method,"params":params})).map_err(|_| error)?;
    input.flush().map_err(|_| error)?;
    for line in output.lines() {
        let msg: Value = serde_json::from_str(&line.map_err(|_| error)?).map_err(|_| error)?;
        if msg["id"] == id && msg.get("method").is_none() {
            return msg.get("result").cloned().ok_or(error);
        }
    }
    Err(error)
}

fn query(profile: &Profile) -> Result<Reading, &'static str> {
    let error = t().codex_error;
    if !profile.home.is_absolute() || !profile.home.is_dir() {
        return Err(t().codex_login);
    }
    let mut command = Command::new(profile.binary.as_ref().ok_or(t().codex_missing)?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command
        .arg("app-server")
        .env("CODEX_HOME", &profile.home)
        .current_dir(&profile.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| t().codex_missing)?;
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    let name = profile.name.clone();
    std::thread::spawn(move || {
        let result = (|| {
            rpc(
                &mut input,
                &mut output,
                1,
                "initialize",
                json!({"clientInfo":{"name":"claude_reset_bar","version":env!("CARGO_PKG_VERSION")}}),
            )?;
            writeln!(input, "{}", json!({"method":"initialized"})).map_err(|_| error)?;
            let info = rpc(
                &mut input,
                &mut output,
                2,
                "account/read",
                json!({"refreshToken":false}),
            )?;
            if info["account"]["type"] != "chatgpt" {
                return Err(t().codex_login);
            }
            let limits = rpc(&mut input, &mut output, 3, "account/rateLimits/read", Value::Null)?;
            parse(&name, &info["account"], &limits)
        })();
        drop(input);
        let _ = tx.send(result);
    });
    let result = rx.recv_timeout(Duration::from_secs(15));
    if result.is_ok() {
        for _ in 0..10 {
            if matches!(child.try_wait(), Ok(Some(_))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    result.unwrap_or(Err(error))
}

pub fn read(profile: &Profile) -> Reading {
    query(profile).unwrap_or_else(|e| Reading::failed(RowKind::Codex, &profile.name, e))
}

#[derive(Debug, Clone)]
pub struct Limit {
    pub key: String,
    pub label: String,
    pub pct: f64,
    pub window: Option<Window>,
    main: bool,
    pub mins: i64,
}

#[derive(Debug, Clone, Default)]
pub struct Details {
    pub identity: String,
    user: String,
    plan: String,
    pub limits: Vec<Limit>,
    credits: Value,
    spend: Value,
    resets: u64,
    blocked: bool,
}

fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default().trim()
}

impl Details {
    pub fn figure(&self) -> Option<(f64, Option<crate::model::Stamp>)> {
        self.limits
            .iter()
            .max_by_key(|l| (l.main, l.mins == 10080, l.mins))
            .map(|l| (l.pct, l.window.map(|w| w.resets_at)))
    }
    pub fn label(&self, name: &str) -> String {
        [name, &self.user, &self.plan]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }
    #[cfg(target_os = "macos")]
    pub fn account_meters(&self) -> Vec<(String, Option<f64>)> {
        self.limits.iter().filter(|l| l.main).map(|l| (l.label.clone(), Some(l.pct))).collect()
    }

    pub fn status(&self) -> String {
        std::iter::once(self.user.clone())
            .chain(
                self.limits
                    .iter()
                    .filter(|l| l.main)
                    .map(|l| format!("{} {}", l.label, pct(l.pct))),
            )
            .collect::<Vec<_>>()
            .join("  ")
    }
    pub fn lines(&self) -> Vec<String> {
        let mut lines: Vec<_> = self
            .limits
            .iter()
            .map(|l| match &l.window {
                Some(w) => window_line(&t().five_hour_line.replacen("5h", &l.label, 1), &l.label, Some(w)),
                None => format!("   {}  {}  {}", l.label, bar(l.pct), pct(l.pct)),
            })
            .collect();
        if self.blocked {
            lines.push(t().codex_blocked.into());
        }
        if self.resets > 0 {
            lines.push(fill(t().codex_resets, &[&self.resets.to_string()]));
        }
        let decimal = |s: &str| s.replace('.', t().decimal_separator);
        let c = &self.credits;
        if c.is_object() {
            let text = if c["unlimited"] == true {
                t().codex_unlimited.to_owned()
            } else if !string(&c["balance"]).is_empty() {
                fill(t().credits_left, &[&decimal(string(&c["balance"]))])
            } else if c["hasCredits"] == true {
                t().credits_on.into()
            } else {
                t().credits_out.into()
            };
            lines.push(fill(t().credits_line, &[&text]));
        }
        let (used, cap) = (string(&self.spend["used"]), string(&self.spend["limit"]));
        if !used.is_empty() && !cap.is_empty() {
            let unit = if self.spend["unit"] == "usd" {
                "USD"
            } else {
                t().codex_unit
            };
            let cap = if cap == "unlimited" {
                t().codex_unlimited.into()
            } else {
                decimal(cap)
            };
            lines.push(format!("   {unit}  {} / {cap}", decimal(used)));
        }
        lines
    }
}

pub(crate) fn parse(name: &str, account: &Value, result: &Value) -> Result<Reading, &'static str> {
    let buckets = result["rateLimitsByLimitId"].as_object();
    let base = buckets
        .and_then(|m| m.get("codex"))
        .filter(|v| v.is_object())
        .unwrap_or(&result["rateLimits"]);
    let user = [string(&account["email"]), string(&account["workspaceName"])]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let mut data = Details {
        identity: format!("{}:{}", string(&result["accountId"]), user),
        user,
        plan: account["planType"]
            .as_str()
            .unwrap_or_else(|| string(&base["planType"]))
            .into(),
        credits: base["credits"].clone(),
        spend: base["individualLimit"].clone(),
        resets: result["rateLimitResetCredits"]["availableCount"]
            .as_u64()
            .unwrap_or_default(),
        blocked: result["ordinaryUsageAllowed"] == false || base["spendControlReached"] == true,
        ..Default::default()
    };
    let mut r = Reading {
        name: name.into(),
        kind: RowKind::Codex,
        ..Default::default()
    };
    let base_id = base["limitId"].as_str().unwrap_or("codex");
    let extra = buckets
        .into_iter()
        .flatten()
        .filter(|(id, _)| *id != "codex" && *id != base_id)
        .map(|(id, v)| (id.as_str(), v));
    for (id, bucket) in std::iter::once((base_id, base)).chain(extra) {
        let main = id == base_id;
        for (slot, fallback) in [("primary", 300), ("secondary", 10080)] {
            let v = &bucket[slot];
            let Some(percent) = v["usedPercent"].as_f64().filter(|v| *v >= 0.) else {
                continue;
            };
            let mins = v["windowDurationMins"].as_i64().filter(|n| *n > 0).unwrap_or(fallback);
            let mut label = if mins % 1440 == 0 {
                format!("{}d", mins / 1440)
            } else if mins % 60 == 0 {
                format!("{}h", mins / 60)
            } else {
                format!("{mins}m")
            };
            if !main {
                label = format!("{} {label}", bucket["limitName"].as_str().unwrap_or(id));
            }
            let window = v["resetsAt"]
                .as_i64()
                .filter(|s| *s >= 1_577_836_800)
                .and_then(|s| DateTime::<Utc>::from_timestamp(s, 0))
                .map(|resets_at| Window {
                    pct: percent,
                    resets_at,
                });
            if main {
                if mins == 10080 {
                    r.seven_day = window;
                } else if mins == 300 {
                    r.five_hour = window;
                }
                r.active |= percent > 0.;
            }
            data.limits.push(Limit {
                key: format!("{id}/{mins}"),
                label,
                pct: percent,
                window,
                main,
                mins,
            });
        }
    }
    if data.limits.is_empty()
        && !data.credits.is_object()
        && !data.spend.is_object()
        && data.resets == 0
        && !data.blocked
    {
        return Err(t().codex_error);
    }
    r.codex = Some(data);
    Ok(r)
}

pub fn self_check() {
    use crate::{i18n::set_language, selfcheck::check, view};
    let account = json!({"email":"a@example.org","planType":"plus","workspaceName":"Work"});
    let base = json!({
        "primary":{"usedPercent":75,"windowDurationMins":300,"resetsAt":1900000000},
        "secondary":{"usedPercent":23,"windowDurationMins":10080,"resetsAt":1900500000},
        "credits":{"hasCredits":true,"balance":"12.50","unlimited":false},
        "individualLimit":{"unit":"usd","used":"3.25","limit":"20"}
    });
    let payload = json!({
        "rateLimits":base,
        "rateLimitsByLimitId":{"codex":base,"spark":{"limitName":"Spark",
            "primary":{"usedPercent":10,"windowDurationMins":60,"resetsAt":1900000100}}},
        "rateLimitResetCredits":{"availableCount":2}
    });
    let row = parse("Codex", &account, &payload).unwrap();
    let data = row.codex.as_ref().unwrap();
    check(
        data.limits.len() == 3 && data.limits[2].label == "Spark 1h",
        "Codex buckets appear once",
    );
    check(
        row.five_hour.unwrap().pct == 75. && row.seven_day.unwrap().pct == 23.,
        "Codex usage and weekly window",
    );
    check(
        RowKind::from_config_value("codex") == Some(RowKind::Codex),
        "Codex tray selection persists",
    );
    let rows = [row];
    let (title, percent) = view::title("Codex", Some(RowKind::Codex), &[], &rows);
    check(
        title == "Codex 23%" && percent == 23.,
        "Codex tray follows the weekly limit",
    );
    set_language("pl");
    let lines = view::reading_lines(&rows).join("\n");
    check(
        lines.contains("12,50") && lines.contains("USD  3,25 / 20") && lines.contains("Dostępne resety: 2"),
        "Codex credits, cap and reset credits",
    );
    set_language("en");
    let weekly = json!({"rateLimits":{"primary":{"usedPercent":100,"windowDurationMins":10080,"resetsAt":null}}});
    let idle = parse("Codex", &account, &weekly).unwrap();
    check(
        idle.bar_figure() == Some((100., None)) && idle.codex.unwrap().lines().len() == 1,
        "Codex weekly-only limit without a countdown",
    );
    check(
        parse("Codex", &account, &json!({})).is_err(),
        "an empty Codex response is not a zero limit",
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rpc_skips_notifications_and_rejects_errors() {
        let mut replies = &b"{\"method\":\"account/updated\"}\n{\"id\":2,\"result\":42}\n{\"id\":3,\"error\":{}}\n"[..];
        let mut requests = Vec::new();
        assert_eq!(
            rpc(&mut requests, &mut replies, 2, "account/read", Value::Null),
            Ok(json!(42))
        );
        assert!(rpc(&mut requests, &mut replies, 3, "account/rateLimits/read", Value::Null).is_err());
    }
    #[test]
    fn credits_only_and_permission_are_independent() {
        let result = json!({"rateLimits":{"credits":{"unlimited":true}},"ordinaryUsageAllowed":false});
        let r = parse("Codex", &Value::Null, &result).unwrap();
        assert_eq!(r.bar_figure(), None);
        let lines = r.codex.unwrap().lines();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("restricted") || lines[0].contains("ograniczony"));
        assert!(lines[1].contains("unlimited") || lines[1].contains("bez limitu"));
    }
}
