use std::collections::BTreeMap;

use serde_json::Value;

use goss_rs::config::{GossConfig, StoreFormat, check_yaml_aliases};
use goss_rs::error::SafetyLimits;
use goss_rs::format::{OutputConfig, available_formats, get_formatter};
use goss_rs::matcher::{ActualValue, build_matcher, evaluate_expectation, gjson};
use goss_rs::resources::{RESULT_FAIL, RESULT_SKIP, RESULT_SUCCESS, TestResult};
use goss_rs::template::TemplateFilter;

fn mutate_bytes(seed: &[u8], iter: u64) -> String {
    let mut buf = seed.to_vec();
    let mut state = iter.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0xdead_beef_cafe_babe;
    let ops = (state % 5) + 1;
    for _ in 0..ops {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let choice = (state >> 32) % 4;
        if buf.is_empty() || choice == 0 {
            buf.push((state & 0x7f) as u8);
        } else if choice == 1 {
            let idx = (state as usize) % buf.len();
            buf[idx] = ((state >> 8) & 0xff) as u8;
        } else if choice == 2 && buf.len() > 1 {
            let idx = (state as usize) % buf.len();
            buf.remove(idx);
        } else if buf.len() < 1024 {
            let idx = (state as usize) % buf.len();
            let b = buf[idx];
            buf.insert(idx, b);
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// Deterministic fuzz smoke harness exercising loader, templates, matcher/gjson, and formatters
/// under tight resource limits on stable Rust (mirrors `fuzz/fuzz_targets/*.rs`).
#[test]
fn fuzz_smoke_all_targets() {
    let limits = SafetyLimits {
        max_yaml_aliases: 32,
        max_template_iterations: 500,
        max_template_depth: 12,
        max_scan_line_bytes: 4096,
        ..Default::default()
    };

    let loader_seeds: &[&[u8]] = &[
        b"file:\n  /etc/hosts:\n    exists: true\n",
        b"{\"matching\":{\"a\":{\"content\":1,\"matches\":{\"and\":[{\"ge\":0},{\"le\":2}]}}}}",
        b"a: &a [x, x]\nb: [*a, *a, *a, *a, *a]\n",
        b"gossfile:\n  a.yaml:\n",
        b"::::[invalid{{{yaml",
    ];
    for (si, seed) in loader_seeds.iter().enumerate() {
        for i in 0..200u64 {
            let input = mutate_bytes(seed, (si as u64) * 1000 + i);
            let _ = check_yaml_aliases(&input, limits.max_yaml_aliases);
            let _ = GossConfig::parse(&input, StoreFormat::Yaml, &limits);
            let _ = GossConfig::parse(&input, StoreFormat::Json, &limits);
        }
    }

    let tmpl_seeds: &[&[u8]] = &[
        b"{{ range until 50 }}{{ . | add1 }}{{ end }}",
        b"{{- define \"r\" -}}{{ template \"r\" . }}{{- end -}}{{ template \"r\" . }}",
        b"{{/* comment */}}{{ if eq .Vars.a \"x\" }}{{ printf \"%04d\" 7 }}{{ end }}",
        b"{{ findStringSubmatch \"(?P<a>\\\\w+)\" \"hi\" | toJson }}",
        b"{{$x := 1}}{{$x = add $x 2}}{{$x}}",
    ];
    let filter = TemplateFilter::new(BTreeMap::new(), limits);
    for (si, seed) in tmpl_seeds.iter().enumerate() {
        for i in 0..200u64 {
            let input = mutate_bytes(seed, (si as u64) * 1000 + i);
            let _ = filter.render(&input);
        }
    }

    let matcher_seeds: &[&[u8]] = &[
        br#"{"and":[{"have-prefix":"a"},{"match-regexp":"^a.*"}]}"#,
        br#"{"gjson":{"a.#(x>1).y":{"contain-element":"z"}}}"#,
        br#"{"semver-constraint":">=1.0.0 <2.0.0 || 3.x"}"#,
        br#"{"have-patterns":["foo","!/bar/","\\!baz"]}"#,
        br#"{"consist-of":[1,2,{"gt":2}]}"#,
    ];
    for (si, seed) in matcher_seeds.iter().enumerate() {
        for i in 0..200u64 {
            let input = mutate_bytes(seed, (si as u64) * 1000 + i);
            let _ = gjson::get(&input, "a.#(x==1)|@reverse");
            if let Ok(v) = serde_json::from_str::<Value>(&input) {
                let _ = build_matcher(&v);
                let _ = evaluate_expectation(&v, ActualValue::from_string(input.clone()), 4096);
            }
        }
    }

    // Formatter smoke over arbitrary XML/JSON/Prometheus-hostile strings
    let hostile = "id<>&\"'\n\r\t\0\\x1b[31m]]>";
    let now = chrono::Local::now();
    let sample = vec![vec![
        TestResult {
            successful: false,
            skipped: false,
            resource_id: hostile.into(),
            resource_type: "Matching".into(),
            property: "matches".into(),
            title: hostile.into(),
            meta: Some(BTreeMap::from([(
                hostile.into(),
                Value::String(hostile.into()),
            )])),
            result: RESULT_FAIL,
            err: Some(hostile.into()),
            matcher_result: Default::default(),
            start_time: now,
            end_time: now,
            duration: std::time::Duration::from_millis(1),
        },
        TestResult {
            successful: false,
            skipped: true,
            resource_id: hostile.into(),
            resource_type: "File".into(),
            property: "mode".into(),
            title: String::new(),
            meta: None,
            result: RESULT_SKIP,
            err: None,
            matcher_result: Default::default(),
            start_time: now,
            end_time: now,
            duration: std::time::Duration::ZERO,
        },
        TestResult {
            successful: true,
            skipped: false,
            resource_id: "ok".into(),
            resource_type: "Command".into(),
            property: "exit-status".into(),
            title: String::new(),
            meta: None,
            result: RESULT_SUCCESS,
            err: None,
            matcher_result: Default::default(),
            start_time: now,
            end_time: now,
            duration: std::time::Duration::ZERO,
        },
    ]];
    let ocfg = OutputConfig {
        format_options: vec![
            "sort".into(),
            "pretty".into(),
            "perfdata".into(),
            "verbose".into(),
        ],
        use_color: false,
    };
    for name in available_formats() {
        let fmt = get_formatter(name).unwrap();
        let mut buf = Vec::new();
        let _ = fmt.output(&mut buf, sample.clone(), &ocfg);
        if *name == "json" || *name == "structured" {
            let _: Value = serde_json::from_slice(&buf).expect("valid JSON output");
        }
    }
}
