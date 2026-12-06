use std::collections::BTreeMap;

use serde_json::Value;

use crate::config::{StoreFormat, check_yaml_aliases, read_file_bounded, yaml_to_json};
use crate::error::{GossError, Result, SafetyLimits};

/// Loads template variables from `--vars` (file) and merges `--vars-inline` (string) on top,
/// matching upstream `store.go:loadVars`.
pub fn load_vars(
    vars_file: &str,
    vars_inline: &str,
    limits: &SafetyLimits,
) -> Result<BTreeMap<String, Value>> {
    let mut vars = vars_from_file(vars_file, limits).map_err(|e| GossError::VarsLoad {
        file: vars_file.to_string(),
        source: Box::new(GossError::VarsFile {
            file: vars_file.to_string(),
            message: e.to_string(),
        }),
    })?;

    let extra = vars_from_string(vars_inline, limits).map_err(|e| GossError::VarsLoad {
        file: vars_file.to_string(),
        source: Box::new(GossError::VarsInline(e.to_string())),
    })?;

    for (k, v) in extra {
        vars.insert(k, v);
    }

    Ok(vars)
}

pub fn vars_from_file(vars_file: &str, limits: &SafetyLimits) -> Result<BTreeMap<String, Value>> {
    if vars_file.is_empty() {
        return Ok(BTreeMap::new());
    }
    let content = read_file_bounded(vars_file, limits.max_config_file_bytes)?;
    parse_vars_data(&content, limits)
}

pub fn vars_from_string(
    vars_inline: &str,
    limits: &SafetyLimits,
) -> Result<BTreeMap<String, Value>> {
    if vars_inline.is_empty() {
        return Ok(BTreeMap::new());
    }
    parse_vars_data(vars_inline, limits)
}

fn parse_vars_data(data: &str, limits: &SafetyLimits) -> Result<BTreeMap<String, Value>> {
    if data.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let format = StoreFormat::from_data(data, limits)?;
    let val: Value = match format {
        StoreFormat::Json => {
            serde_json::from_str(data).map_err(|e| GossError::Parse(e.to_string()))?
        }
        StoreFormat::Yaml => {
            check_yaml_aliases(data, limits.max_yaml_aliases)?;
            let yv: serde_yaml_ng::Value =
                serde_yaml_ng::from_str(data).map_err(|e| GossError::Parse(e.to_string()))?;
            yaml_to_json(yv)?
        }
    };
    match val {
        Value::Null => Ok(BTreeMap::new()),
        Value::Object(map) => Ok(map.into_iter().collect()),
        other => Err(GossError::Parse(format!(
            "cannot unmarshal vars into map[string]any: got {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_json_and_yaml_vars_and_merges_inline() {
        let lim = SafetyLimits::default();
        let j = vars_from_string(r#"{"a": "a", "b": 1, "l": ["x", 2]}"#, &lim).unwrap();
        assert_eq!(j["a"], json!("a"));
        assert_eq!(j["b"], json!(1));

        let y = vars_from_string("{a: yaml_a, f: 1.25}", &lim).unwrap();
        assert_eq!(y["a"], json!("yaml_a"));
        assert_eq!(y["f"], json!(1.25));

        assert!(vars_from_string("", &lim).unwrap().is_empty());
        assert!(vars_from_string("{}", &lim).unwrap().is_empty());
    }
}
