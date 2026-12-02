//! Domain-neutral evidence items and deterministic recheck rules.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "reason", rename_all = "snake_case")]
pub enum ItemStatus {
    Pending,
    Verified,
    Failed(String),
    Blocked(String),
}

/// One unit of evidence returned by an expert.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub source: String,
    pub url: String,
    #[serde(flatten)]
    pub attrs: Map<String, Value>,
    #[serde(default = "default_status")]
    pub status: ItemStatus,
}

fn default_status() -> ItemStatus {
    ItemStatus::Pending
}

/// Result of reopening an Item's source URL via `open`.
#[derive(Debug, Clone, PartialEq)]
pub enum Check {
    Ok(Value),
    Blocked(String),
}

/// Deterministic rule comparing `item.attrs[attr]` against `check[check_field]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecheckRule {
    Relative {
        attr: String,
        check_field: String,
        tolerance: f64,
    },
    Exact {
        attr: String,
        check_field: String,
    },
    Contains {
        attr: String,
        check_field: String,
    },
}

fn normalize_ws_lower(s: &str) -> String {
    let cleaned = s
        .replace(['\u{201C}', '\u{201D}'], "\"")
        .replace(['\u{2018}', '\u{2019}'], "'")
        .replace(['\u{2013}', '\u{2014}'], "-")
        .replace('\u{00AD}', "")
        .replace("**", "")
        .replace("__", "");
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Checks one rule against a reopened page.
/// A `Blocked` source is never a failure (`None` here; callers mark `ItemStatus::Blocked` separately).
pub fn recheck_problem(rule: &RecheckRule, item: &Item, check: &Check) -> Option<String> {
    let Check::Ok(page) = check else {
        return None;
    };
    match rule {
        RecheckRule::Relative { attr, check_field, tolerance } => {
            let expected = item.attrs.get(attr).and_then(Value::as_f64);
            let actual = page.get(check_field).and_then(Value::as_f64);
            match (expected, actual) {
                (Some(e), Some(a)) if e != 0.0 => {
                    let diff = (a - e).abs() / e.abs();
                    if diff > *tolerance {
                        Some(format!(
                            "`{attr}` varió {:.1}% (esperado {e}, página {a}, tolerancia {:.1}%)",
                            diff * 100.0,
                            tolerance * 100.0
                        ))
                    } else {
                        None
                    }
                }
                (Some(0.0), Some(a)) => {
                    if a.abs() > *tolerance {
                        Some(format!("`{attr}` varió respecto a 0 (página {a}, tolerancia {tolerance})"))
                    } else {
                        None
                    }
                }
                _ => Some(format!("faltan valores numéricos para `{attr}`/`{check_field}`")),
            }
        }
        RecheckRule::Exact { attr, check_field } => {
            let expected = item.attrs.get(attr).and_then(Value::as_str);
            let actual = page.get(check_field).and_then(Value::as_str);
            match (expected, actual) {
                (Some(e), Some(a)) => {
                    if normalize_ws_lower(e) != normalize_ws_lower(a) {
                        Some(format!("`{attr}` no coincide (esperado `{e}`, página `{a}`)"))
                    } else {
                        None
                    }
                }
                _ => Some(format!("faltan textos para `{attr}`/`{check_field}`")),
            }
        }
        RecheckRule::Contains { attr, check_field } => {
            let needle = item.attrs.get(attr).and_then(Value::as_str);
            let haystack = page.get(check_field).and_then(Value::as_str);
            match (needle, haystack) {
                (Some(n), Some(h)) if !n.trim().is_empty() => {
                    if !normalize_ws_lower(h).contains(&normalize_ws_lower(n)) {
                        Some(format!("`{attr}` no aparece en `{check_field}` al reabrir la fuente"))
                    } else {
                        None
                    }
                }
                _ => Some(format!("falta `{attr}` o `{check_field}` para comprobar cita")),
            }
        }
    }
}

/// Evaluates all recheck rules for an item and updates its `status`.
pub fn apply_recheck(rules: &[RecheckRule], item: &mut Item, check: &Check) {
    if let Check::Blocked(reason) = check {
        item.status = ItemStatus::Blocked(reason.clone());
        return;
    }
    for rule in rules {
        if let Some(problem) = recheck_problem(rule, item, check) {
            item.status = ItemStatus::Failed(problem);
            return;
        }
    }
    item.status = ItemStatus::Verified;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn round_trips_item_and_attrs() {
        let raw = json!({
            "id": "i1",
            "source": "fuente-a",
            "url": "https://example.com/1",
            "quote": "El texto exacto",
            "metric": 100.0
        });
        let item: Item = serde_json::from_value(raw).unwrap();
        assert_eq!(item.source, "fuente-a");
        assert_eq!(item.attrs["quote"], "El texto exacto");
        assert_eq!(item.status, ItemStatus::Pending);
    }

    #[test]
    fn checks_relative_exact_contains_and_blocked() {
        let mut item: Item = serde_json::from_value(json!({
            "id": "i1",
            "source": "web",
            "url": "https://example.com",
            "amount": 100.0,
            "author": "  Ada   Lovelace ",
            "quote": "el motor analítico"
        }))
        .unwrap();

        let rules = vec![
            RecheckRule::Relative { attr: "amount".into(), check_field: "amount".into(), tolerance: 0.05 },
            RecheckRule::Exact { attr: "author".into(), check_field: "author".into() },
            RecheckRule::Contains { attr: "quote".into(), check_field: "text".into() },
        ];

        // Blocked is never Failed
        apply_recheck(&rules, &mut item, &Check::Blocked("429".into()));
        assert_eq!(item.status, ItemStatus::Blocked("429".into()));

        // Within tolerance + normalized match -> Verified
        let ok_page = Check::Ok(json!({
            "amount": 104.0,
            "author": "ada lovelace",
            "text": "Notas sobre   EL MOTOR\nanalítico en 1843."
        }));
        apply_recheck(&rules, &mut item, &ok_page);
        assert_eq!(item.status, ItemStatus::Verified);

        // Missing quote -> Failed
        let bad_page = Check::Ok(json!({
            "amount": 100.0,
            "author": "Ada Lovelace",
            "text": "Otra frase distinta."
        }));
        apply_recheck(&rules, &mut item, &bad_page);
        assert!(matches!(item.status, ItemStatus::Failed(_)));

        // Out of tolerance -> Failed
        let drift_page = Check::Ok(json!({
            "amount": 110.0,
            "author": "Ada Lovelace",
            "text": "El motor analítico."
        }));
        apply_recheck(&rules, &mut item, &drift_page);
        assert!(matches!(item.status, ItemStatus::Failed(_)));

        // Unknown field inside RecheckRule must be rejected by serde
        let bad_rule = serde_json::from_value::<RecheckRule>(json!({
            "kind": "contains",
            "attr": "quote",
            "check_field": "text",
            "typo_field": true
        }));
        assert!(bad_rule.is_err(), "RecheckRule debe rechazar campos desconocidos");

        // Typographic normalization (smart quotes, en-dash, markdown bold) + negative/zero relative values
        let mut typo_item: Item = serde_json::from_value(json!({
            "id": "i2",
            "source": "web",
            "url": "https://example.com",
            "delta": -10.0,
            "quote": "tasa — “91,4 %”"
        }))
        .unwrap();
        let typo_rules = vec![
            RecheckRule::Relative { attr: "delta".into(), check_field: "delta".into(), tolerance: 0.05 },
            RecheckRule::Contains { attr: "quote".into(), check_field: "text".into() },
        ];
        apply_recheck(
            &typo_rules,
            &mut typo_item,
            &Check::Ok(json!({"delta": -10.2, "text": "**Tasa** - \"91,4 %\" confirmada."})),
        );
        assert_eq!(typo_item.status, ItemStatus::Verified);
    }
}
