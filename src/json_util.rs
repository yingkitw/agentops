use anyrepair::traits::Repair;
use anyrepair::JsonRepairer;

use crate::error::{AgentOpsError, Result};

/// Parse JSON text, repairing common malformation via `anyrepair` on failure.
pub fn parse_json_value(text: &str) -> Result<serde_json::Value> {
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(v) => Ok(v),
        Err(first) => {
            let mut repairer = JsonRepairer::new();
            let repaired = repairer.repair(text).map_err(|e| {
                AgentOpsError::msg(format!("json repair failed ({first}): {e}"))
            })?;
            serde_json::from_str(&repaired).map_err(|e| {
                AgentOpsError::msg(format!("json still invalid after repair ({first}): {e}"))
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_strict_json() {
        let v = parse_json_value(r#"{"ok":true}"#).unwrap();
        assert_eq!(v["ok"], true);
    }

    #[test]
    fn repairs_trailing_comma() {
        let v = parse_json_value(r#"{"a":1,}"#).unwrap();
        assert_eq!(v["a"], 1);
    }
}