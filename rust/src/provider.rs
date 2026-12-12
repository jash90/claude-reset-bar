//! Services read with one API key per account.
use crate::http::{bearer_json, FetchError};
use crate::i18n::t;
use crate::model::{Money, Reading, RowKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Provider {
    Zai,
    Vast,
    OpenRouter,
}

impl Provider {
    pub fn kind(self) -> RowKind {
        match self {
            Self::Zai => RowKind::Zai,
            Self::Vast => RowKind::Vast,
            Self::OpenRouter => RowKind::OpenRouter,
        }
    }
    pub fn list(self) -> &'static str {
        match self {
            Self::Zai => "zai_accounts",
            Self::Vast => "vast_accounts",
            Self::OpenRouter => "openrouter_accounts",
        }
    }
    pub fn read(self, name: &str, key: &str) -> Result<Reading, FetchError> {
        self.fetch(name, key).map_err(|e| match e {
            FetchError::Status(code @ (401 | 403)) => {
                let message = if t().code == "pl" {
                    "Sprawdź klucz API i jego uprawnienia."
                } else {
                    "Check the API key and its permissions."
                };
                FetchError::Other(format!(
                    "{} · HTTP {code}. {message}",
                    self.kind().type_text()
                ))
            }
            other => other,
        })
    }

    fn fetch(self, name: &str, key: &str) -> Result<Reading, FetchError> {
        if key.is_empty()
            || !key.bytes().all(|b| b.is_ascii_graphic())
            || key.starts_with("sk-ant-")
            || (key.starts_with("sk-or-") && self != Self::OpenRouter)
        {
            return Err(FetchError::Status(401));
        }
        let wallet = match self {
            Self::Zai => return crate::zai::read(name, key),
            Self::Vast => vast(&bearer_json(
                "https://console.vast.ai/api/v0/users/current/",
                key,
            )?),
            Self::OpenRouter => match bearer_json("https://openrouter.ai/api/v1/credits", key) {
                Ok(body) => credits(&body),
                Err(FetchError::Status(401 | 403)) => {
                    key_usage(&bearer_json("https://openrouter.ai/api/v1/key", key)?)
                }
                Err(e) => return Err(e),
            },
        }
        .ok_or_else(|| FetchError::Other(t().shape_error.into()))?;
        Ok(Reading {
            name: name.into(),
            kind: self.kind(),
            wallet: Some(wallet),
            ..Default::default()
        })
    }
}

#[derive(Clone, Debug)]
pub enum Wallet {
    VastCredit {
        credit: f64,
        balance: Option<f64>,
    },
    Account {
        balance: f64,
        used: Option<f64>,
    },
    Key {
        remaining: Option<f64>,
        limit: Option<f64>,
        used: f64,
        month: Option<f64>,
    },
}

fn amount(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| n.is_finite() && n.abs() < 1e15)
}
fn vast(v: &Value) -> Option<Wallet> {
    if v["success"] == false {
        return None;
    }
    // Top-ups can change credit while balance remains zero. Never sum them.
    let balance = amount(&v["balance"]);
    if let Some(credit) = amount(&v["credit"]) {
        return Some(Wallet::VastCredit { credit, balance });
    }
    Some(Wallet::Account { balance: balance?, used: None })
}
fn credits(v: &Value) -> Option<Wallet> {
    let d = &v["data"];
    let used = amount(&d["total_usage"])?;
    Some(Wallet::Account {
        balance: amount(&d["total_credits"])? - used,
        used: Some(used),
    })
}
fn key_usage(v: &Value) -> Option<Wallet> {
    let d = &v["data"];
    Some(Wallet::Key {
        remaining: amount(&d["limit_remaining"]),
        limit: amount(&d["limit"]),
        used: amount(&d["usage"])?,
        month: amount(&d["usage_monthly"]),
    })
}

fn usd(n: f64) -> String {
    crate::format::money(&Money {
        minor: (n * 100.).round() as i64,
        currency: "USD".into(),
        exponent: 2,
    })
}
impl Wallet {
    pub fn summary(&self) -> String {
        let pl = t().code == "pl";
        let (label, value) = match *self {
            Self::VastCredit { credit, .. } => (if pl { "Kredyty" } else { "Credits" }, credit),
            Self::Account { balance, .. } => (if pl { "Saldo" } else { "Balance" }, balance),
            Self::Key {
                remaining: Some(left),
                ..
            } => (
                if pl {
                    "Zostało na kluczu"
                } else {
                    "Key remaining"
                },
                left,
            ),
            Self::Key { used, .. } => (if pl { "Wydano z klucza" } else { "Key spent" }, used),
        };
        format!("{label} {}", usd(value))
    }
    pub fn lines(&self) -> Vec<String> {
        let pl = t().code == "pl";
        let mut lines = vec![self.summary()];
        match *self {
            Self::VastCredit { balance: Some(n), credit } if n != 0. && n != credit => {
                lines.push(format!("{} {}", if pl { "Saldo" } else { "Balance" }, usd(n)));
            }
            Self::Account { used: Some(n), .. } => lines.push(format!(
                "{} {}",
                if pl {
                    "Wydano łącznie"
                } else {
                    "Total spent"
                },
                usd(n)
            )),
            Self::Key { month, .. } => {
                if let Some(n) = month {
                    lines.push(format!(
                        "{} {}",
                        if pl { "W tym miesiącu" } else { "This month" },
                        usd(n)
                    ))
                }
            }
            _ => {}
        }
        lines
    }
    pub fn percent(&self) -> Option<f64> {
        match *self {
            Self::Key {
                remaining: Some(left),
                limit: Some(cap),
                ..
            } if cap > 0. => Some(((1. - left / cap) * 100.).clamp(0., 100.)),
            _ => None,
        }
    }
}

pub fn self_check() {
    use serde_json::json;
    for p in [Provider::Zai, Provider::Vast, Provider::OpenRouter] {
        assert!(p
            .read("test", "sk-ant-bogus")
            .unwrap_err()
            .to_string()
            .contains("401"));
        assert_eq!(
            RowKind::from_config_value(p.kind().config_value()),
            Some(p.kind())
        );
    }
    let cfg = crate::config::parse_config(
        r#"{"vast_accounts":[{"name":"gpu","keychain":true}],"openrouter_accounts":[{"name":"router","keychain":true}]}"#,
    );
    assert_eq!(cfg.configured_names(), ["gpu", "router"]);
    assert_eq!(
        crate::secrets::key_account(crate::secrets::KeyKind::Api(Provider::Zai), "test"),
        "zai:test"
    );
    assert!(matches!(
        vast(&json!({"balance":"-2.50"})),
        Some(Wallet::Account { balance: -2.5, .. })
    ));
    assert!(vast(&json!({"balance":null})).is_none());
    let before = vast(&json!({"balance":0,"credit":"0.00"})).unwrap();
    let after = vast(&json!({"balance":0,"credit":8.644})).unwrap();
    assert_ne!(before.summary(), after.summary());
    assert!(after.summary().contains(&usd(8.64)));
    assert_eq!(after.lines().len(), 1);
    assert_eq!(vast(&json!({"credit":0,"balance":-1})).unwrap().lines().len(), 2);
    assert!(vast(&json!({"success":false,"credit":12})).is_none());
    assert!(credits(&json!({"data":{"total_usage":0}})).is_none());
    assert!(matches!(
        credits(&json!({"data":{"total_credits":10,"total_usage":3.25}})),
        Some(Wallet::Account { balance: 6.75, .. })
    ));
    let key = key_usage(&json!({"data":{"usage":45,"limit":10,"limit_remaining":2.5}})).unwrap();
    assert_eq!(key.percent(), Some(75.));
    assert!(matches!(
        key_usage(&json!({"data":{"usage":0,"limit_remaining":null}})),
        Some(Wallet::Key {
            remaining: None,
            ..
        })
    ));
    let r = Reading {
        name: "gpu".into(),
        kind: RowKind::Vast,
        wallet: vast(&json!({"balance":0})),
        ..Default::default()
    };
    assert!(crate::view::title("gpu", Some(RowKind::Vast), &[], &[r])
        .0
        .contains("Vast.ai"));
}
