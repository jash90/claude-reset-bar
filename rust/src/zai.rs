//! Global Z.ai GLM Coding Plan. Never send these credentials to a model endpoint.
use crate::http::FetchError;
use crate::i18n::t;
use crate::model::{Reading, RowKind, Window};
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct Limit {
    pub label: &'static str,
    pub pct: f64,
    pub window: Option<Window>,
}

pub fn read(name: &str, key: &str) -> Result<Reading, FetchError> {
    if key.is_empty() || key.starts_with("sk-ant-") || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(FetchError::Status(401));
    }
    let body = crate::http::bearer_json("https://api.z.ai/api/monitor/usage/quota/limit",key)?;
    parse(name, &body)
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| n.is_finite())
}

fn parse(name: &str, body: &Value) -> Result<Reading, FetchError> {
    let bad = || {
        FetchError::Other(
            if t().code == "pl" {
                "Sprawdź klucz Z.ai i aktywność planu GLM Coding Plan."
            } else {
                "Check the Z.ai API key and GLM Coding Plan subscription."
            }
            .into(),
        )
    };
    if let Some(code @ (401 | 403 | 429)) = body["code"].as_u64() {
        return Err(FetchError::Status(code as u16));
    }
    if body["success"] == false || number(&body["code"]).is_some_and(|c| c != 200. && c != 0.) {
        return Err(bad());
    }
    let mut row = Reading {
        kind: RowKind::Zai,
        name: name.into(),
        ..Default::default()
    };
    let mut limits = [None, None, None];
    for item in body["data"]["limits"].as_array().ok_or_else(bad)? {
        let (index, label) = match (
            item["type"].as_str(),
            number(&item["unit"]),
            number(&item["number"]),
        ) {
            (Some("TOKENS_LIMIT" | "CREDIT_LIMIT"), Some(3.), Some(5.)) => (0, "5h"),
            (Some("TOKENS_LIMIT" | "CREDIT_LIMIT"), Some(6.), Some(1.)) => (1, "7d"),
            (Some("TIME_LIMIT" | "TIMES_LIMIT"), _, _) => (2, "MCP"),
            _ => continue,
        };
        let Some(pct) = number(&item["percentage"])
            .or_else(|| {
                let total = number(&item["usage"]).filter(|n| *n > 0.)?;
                Some(100. * number(&item["currentValue"])? / total)
            })
            .filter(|v| v.is_finite() && *v >= 0.)
        else {
            continue;
        };
        let window = number(&item["nextResetTime"])
            .filter(|n| *n > 0.)
            .and_then(|n| chrono::DateTime::from_timestamp_millis(n as i64))
            .map(|resets_at| Window { pct, resets_at });
        limits[index] = Some(Limit { label, pct, window });
    }
    if limits[0].is_none() && limits[1].is_none() {
        return Err(bad());
    }
    row.five_hour = limits[0].as_ref().and_then(|l| l.window);
    row.seven_day = limits[1].as_ref().and_then(|l| l.window);
    row.zai = limits.into_iter().flatten().collect();
    Ok(row)
}

pub fn self_check() {
    use serde_json::json;
    let data = json!({"code":200,"success":true,"data":{"limits":[
        {"type":"TIME_LIMIT","percentage":99},
        {"type":"CREDIT_LIMIT","unit":6,"number":1,"percentage":"42.5"},
        {"type":"TOKENS_LIMIT","unit":3,"number":5,"percentage":0,"nextResetTime":1800000000000_i64},
        {"type":"TOKENS_LIMIT","unit":3,"number":1,"percentage":90}
    ]}});
    let r = parse("work", &data).unwrap();
    assert_eq!(r.bar_figure(), Some((42.5, None)));
    assert_eq!(r.five_hour.unwrap().resets_at.timestamp(), 1800000000);
    assert_eq!(r.zai[2].label, "MCP");
    assert!(parse("", &json!({"success":false,"data":data["data"]})).is_err());
    assert!(parse("", &json!({"data":{"limits":[]}})).is_err());
}
