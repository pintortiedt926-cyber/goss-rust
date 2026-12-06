pub mod builtins;
pub mod eval;
pub mod lexer;
pub mod parser;
pub mod printf;
pub mod sprig;
pub mod value;

use std::collections::BTreeMap;

use serde_json::Value as JsonValue;

use crate::error::{GossError, Result, SafetyLimits};
use crate::template::value::TmplValue;

/// Native Rust Go `text/template` engine configured with Goss's functions, Sprig v3,
/// and `missingkey=error`.
#[derive(Debug, Clone)]
pub struct TemplateFilter {
    vars: BTreeMap<String, TmplValue>,
    limits: SafetyLimits,
}

impl TemplateFilter {
    pub fn new(vars: BTreeMap<String, JsonValue>, limits: SafetyLimits) -> Self {
        let converted = vars
            .into_iter()
            .map(|(k, v)| (k, TmplValue::from_json(v)))
            .collect();
        Self {
            vars: converted,
            limits,
        }
    }

    pub fn render(&self, input: &str) -> Result<String> {
        let tokens = lexer::lex(input).map_err(GossError::Template)?;
        let parsed = parser::parse(&tokens).map_err(GossError::Template)?;
        let root = TmplValue::RootVars {
            vars: self.vars.clone(),
        };
        eval::execute(&parsed, root, &self.limits).map_err(GossError::Template)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn render_with(tmpl: &str, vars: BTreeMap<String, JsonValue>) -> Result<String> {
        TemplateFilter::new(vars, SafetyLimits::default()).render(tmpl)
    }

    #[test]
    fn renders_goss_mkslice_pipeline_and_trimming() {
        let tmpl = r#"file:
{{range mkSlice "/etc/PAsswD" "/etc/group"}}
  {{. | toLower}}:
    exists: true
{{- end}}
"#;
        let out = render_with(tmpl, BTreeMap::new()).unwrap();
        assert!(out.contains("/etc/passwd:"));
        assert!(out.contains("/etc/group:"));
    }

    #[test]
    fn enforces_missingkey_error_on_field_but_not_index() {
        let mut vars = BTreeMap::new();
        vars.insert("os".into(), json!({"name": "ubuntu"}));

        let err = render_with("{{.Vars.missing}}", vars.clone()).unwrap_err();
        assert!(err.to_string().contains("map has no entry for key"));

        let ok = render_with(
            "{{if index .Vars \"os\" \"proxy\"}}yes{{else}}no{{end}}",
            vars,
        )
        .unwrap();
        assert_eq!(ok, "no");
    }

    #[test]
    fn supports_variables_reassignment_range_break_continue_and_define() {
        let tmpl = r#"{{- define "greet" -}}hi {{.}}!{{- end -}}
{{- $acc := "" -}}
{{- range $i, $v := list "a" "b" "c" "d" -}}
  {{- if eq $v "b" -}}{{continue}}{{- end -}}
  {{- if eq $v "d" -}}{{break}}{{- end -}}
  {{- $acc = printf "%s%d:%s," $acc $i $v -}}
{{- end -}}
{{$acc}}|{{template "greet" "world"}}"#;
        let out = render_with(tmpl, BTreeMap::new()).unwrap();
        assert_eq!(out, "0:a,2:c,|hi world!");
    }

    #[test]
    fn supports_find_string_submatch_named_and_indexed_and_errors_on_bad_regex() {
        let named = render_with(
            r#"{{ $m := findStringSubmatch "(?P<k>\\w+)=(?P<v>\\d+)" "port=8080" }}{{get $m "k"}}:{{get $m "v"}}"#,
            BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(named, "port:8080");

        let idx = render_with(
            r#"{{ $m := findStringSubmatch "(\\w+)=(\\d+)" "port=8080" }}{{get $m "1"}}:{{get $m "2"}}"#,
            BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(idx, "port:8080");

        let bad = render_with(
            r#"{{ findStringSubmatch "[invalid" "abc" }}"#,
            BTreeMap::new(),
        );
        assert!(bad.is_err());
    }

    #[test]
    fn supports_sprig_functions() {
        let mut vars = BTreeMap::new();
        vars.insert("items".into(), json!(["c", "a", "b", "a"]));
        let tmpl = r#"{{ .Vars.items | uniq | sortAlpha | join "," }}|{{ "hello" | b64enc | b64dec }}|{{ add 2 3 4 }}|{{ default "fallback" "" }}|{{ ternary "Y" "N" true }}|{{ semverCompare ">=1.0.0 <2.0.0" "1.5.2" }}"#;
        let out = render_with(tmpl, vars).unwrap();
        assert_eq!(out, "a,b,c|hello|9|fallback|Y|true");
    }

    #[test]
    fn supports_with_else_with_and_comments() {
        let tmpl =
            r#"{{/* comment */}}{{- with "" -}}bad{{- else with "ok" -}}{{. | upper}}{{- end -}}"#;
        assert_eq!(render_with(tmpl, BTreeMap::new()).unwrap(), "OK");
    }

    #[test]
    fn short_circuits_and_or() {
        let mut vars = BTreeMap::new();
        vars.insert("ok".into(), json!(false));
        let out = render_with("{{and .Vars.ok .Vars.missing}}", vars).unwrap();
        assert_eq!(out, "false");
    }
}
