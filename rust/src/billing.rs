//! Manual mapping only. WebKit owns the credentials, config only identifies the store.
use crate::{
    config,
    model::{Reading, RowKind},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Link {
    pub kind: RowKind,
    pub name: String,
    #[serde(default)]
    pub identity: String,
    pub id: String,
}

pub fn provider(kind: RowKind) -> Option<&'static str> {
    match kind {
        RowKind::ClaudeCode | RowKind::Token | RowKind::SessionKey => Some("Claude"),
        RowKind::Codex => Some("OpenAI"),
        _ => None,
    }
}

pub fn identity(row: &Reading) -> Option<String> {
    if row.last_seen.is_some() {
        return None;
    }
    if row.kind == RowKind::Codex {
        let id = &row.codex.as_ref()?.identity;
        return (id != ":" && !id.is_empty()).then(|| id.clone());
    }
    if row.kind == RowKind::ClaudeCode && !row.name.contains('@') {
        return None;
    }
    provider(row.kind).map(|_| String::new())
}

pub fn valid_id(kind: RowKind, id: &str) -> bool {
    let Some(service) = provider(kind) else {
        return false;
    };
    id == service
        || (id.len() == 36
            && id.bytes().enumerate().all(|(i, c)| {
                if [8, 13, 18, 23].contains(&i) {
                    c == b'-'
                } else {
                    c.is_ascii_hexdigit() && !c.is_ascii_lowercase()
                }
            })
            && id != "26F01C15-7351-4151-8876-23CCD14F6071")
}

impl Link {
    pub fn matches(&self, row: &Reading) -> bool {
        self.kind == row.kind
            && self.name == row.name
            && valid_id(self.kind, &self.id)
            && identity(row).as_ref() == Some(&self.identity)
    }
}

pub fn relink(doc: &mut Map<String, Value>, kind: RowKind, from: &str, to: Option<&str>) {
    let Some(entries) = doc.get_mut("billing_links").and_then(Value::as_array_mut) else {
        return;
    };
    entries.retain_mut(|v| {
        if v["kind"] != json!(kind) || v["name"] != from {
            return true;
        }
        if let Some(name) = to {
            v["name"] = json!(name);
            true
        } else {
            false
        }
    });
}

pub fn update(link: Link, remove: bool) -> Result<(), String> {
    let invalid = if crate::i18n::t().code == "pl" {
        "Sprawdź konto i powiązanie API."
    } else {
        "Check the account and API link."
    };
    let mut links = config::load_config().billing_links;
    if !valid_id(link.kind, &link.id) {
        return Err(invalid.into());
    }
    if remove {
        if !links.contains(&link) {
            return Err(invalid.into());
        }
        links.retain(|l| *l != link);
    } else {
        let active = crate::app::snapshot().0.iter().any(|r| link.matches(r));
        if !(active
            || (matches!(link.kind, RowKind::SessionKey | RowKind::Token)
                && link.identity.is_empty()
                && crate::accounts::rows()
                    .iter()
                    .any(|r| r.kind == link.kind && r.name == link.name)))
            || links.iter().any(|l| {
                l.id == link.id
                    || (l.kind == link.kind && l.name == link.name && l.identity == link.identity)
            })
        {
            return Err(invalid.into());
        }
        links.push(link);
    }
    config::edit_config(|doc| config::set_field(doc, "billing_links", Some(json!(links))))
        .map_err(|e| e.to_string())
}

pub fn check() {
    let link = Link {
        kind: RowKind::ClaudeCode,
        name: "test@example.com".into(),
        identity: String::new(),
        id: "Claude".into(),
    };
    let mut row = Reading {
        name: link.name.clone(),
        kind: link.kind,
        ..Default::default()
    };
    assert!(link.matches(&row));
    row.kind = RowKind::Token;
    assert!(!link.matches(&row));
    assert!(!valid_id(RowKind::Codex, "Claude"));
    assert!(!valid_id(RowKind::Vast, "OpenAI"));
    assert!(!valid_id(
        RowKind::Token,
        "26F01C15-7351-4151-8876-23CCD14F6071"
    ));
    let mut profile = Reading {
        kind: RowKind::Codex,
        name: "Codex".into(),
        codex: Some(Default::default()),
        ..Default::default()
    };
    profile.codex.as_mut().unwrap().identity = "first".into();
    let codex = Link {
        kind: RowKind::Codex,
        name: "Codex".into(),
        identity: "first".into(),
        id: "OpenAI".into(),
    };
    assert!(codex.matches(&profile));
    profile.codex.as_mut().unwrap().identity = "second".into();
    assert!(!codex.matches(&profile));
    let mut doc = json!({"billing_links":[link,{"name":"test@example.com","kind":"Token","id":"12345678-ABCD-4000-8888-0123456789AB"}]});
    relink(
        doc.as_object_mut().unwrap(),
        RowKind::Token,
        &row.name,
        Some("work"),
    );
    assert_eq!(doc["billing_links"][1]["name"], "work");
    relink(doc.as_object_mut().unwrap(), RowKind::Token, "work", None);
    assert_eq!(doc["billing_links"], json!([link]));
}
