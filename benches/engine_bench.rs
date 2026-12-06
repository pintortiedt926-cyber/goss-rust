use std::collections::BTreeMap;

use criterion::{Criterion, black_box, criterion_group, criterion_main};
use serde_json::json;

use goss_rs::config::{GossConfig, StoreFormat};
use goss_rs::error::SafetyLimits;
use goss_rs::matcher::{ActualValue, evaluate_default};
use goss_rs::template::TemplateFilter;

fn bench_matchers(c: &mut Criterion) {
    let gjson_doc = r#"{"service":{"name":"api","replicas":5,"tags":["prod","v2","eu"]}}"#;
    let gjson_spec = json!({
        "gjson": {
            "service.name": "api",
            "service.replicas": {"ge": 3},
            "service.tags": {"contain-element": "prod"}
        }
    });
    c.bench_function("matcher/gjson_nested", |b| {
        b.iter(|| {
            evaluate_default(
                black_box(&gjson_spec),
                ActualValue::from_string(black_box(gjson_doc).to_string()),
            )
        })
    });

    let pat_body: std::sync::Arc<[u8]> = (0..200)
        .map(|i| format!("line-{i}: value={}", i * 7))
        .collect::<Vec<_>>()
        .join("\n")
        .into_bytes()
        .into();
    let pat_spec = json!(["line-150", "/^line-199: value=\\d+$/", "!forbidden"]);
    c.bench_function("matcher/have_patterns_200_lines", |b| {
        b.iter(|| {
            evaluate_default(
                black_box(&pat_spec),
                ActualValue::from_reader(
                    std::io::Cursor::new(std::sync::Arc::clone(black_box(&pat_body))),
                    "*bytes.Reader",
                ),
            )
        })
    });
}

fn bench_templates(c: &mut Criterion) {
    let mut vars = BTreeMap::new();
    let pkgs: Vec<String> = (0..100).map(|i| format!("pkg-{i}")).collect();
    vars.insert("packages".into(), json!(pkgs));
    let filter = TemplateFilter::new(vars, SafetyLimits::default());
    let tmpl = "package:\n{{- range .Vars.packages }}\n  {{ . | upper | lower }}:\n    installed: true\n{{- end }}\n";

    c.bench_function("template/render_100_resources", |b| {
        b.iter(|| filter.render(black_box(tmpl)).unwrap())
    });
}

fn bench_config_parse(c: &mut Criterion) {
    let mut yaml = String::from("matching:\n");
    for i in 0..200 {
        yaml.push_str(&format!(
            "  item_{i}:\n    content: val_{i}\n    matches: val_{i}\n"
        ));
    }
    let lim = SafetyLimits::default();
    c.bench_function("config/parse_200_yaml", |b| {
        b.iter(|| GossConfig::parse(black_box(&yaml), StoreFormat::Yaml, &lim).unwrap())
    });
}

criterion_group!(benches, bench_matchers, bench_templates, bench_config_parse);
criterion_main!(benches);
