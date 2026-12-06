use std::collections::BTreeMap;
use std::time::Duration;

use proptest::prelude::*;
use serde_json::Value;

use goss_rs::config::{GossConfig, StoreFormat, check_yaml_aliases};
use goss_rs::duration::{format_go_duration, parse_go_duration};
use goss_rs::error::SafetyLimits;
use goss_rs::format::{prometheus::escape_label, xml_escape};
use goss_rs::matcher::diff::unified_diff;
use goss_rs::matcher::patterns::match_patterns;
use goss_rs::matcher::semver::{Version, VersionRange};
use goss_rs::matcher::{ActualValue, build_matcher, evaluate_expectation, gjson};
use goss_rs::platform::dns::decode_answers;
use goss_rs::platform::kernel_param::sysctl_key_to_relpath;
use goss_rs::platform::mount::parse_mountinfo;
use goss_rs::platform::port::parse_proc_net;
use goss_rs::platform::process::parse_proc_stat_comm;
use goss_rs::template::TemplateFilter;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn duration_roundtrip_ms(ms in 0u64..100_000_000u64) {
        let d = Duration::from_millis(ms);
        let formatted = format_go_duration(d);
        let parsed = parse_go_duration(&formatted).expect("formatted duration must parse");
        prop_assert_eq!(parsed, d);
    }

    #[test]
    fn duration_parser_never_panics(s in "\\PC{0,64}") {
        let _ = parse_go_duration(&s);
    }

    #[test]
    fn config_loader_never_panics(s in "\\PC{0,512}") {
        let lim = SafetyLimits {
            max_yaml_aliases: 16,
            ..Default::default()
        };
        let _ = check_yaml_aliases(&s, lim.max_yaml_aliases);
        let _ = GossConfig::parse(&s, StoreFormat::Yaml, &lim);
        let _ = GossConfig::parse(&s, StoreFormat::Json, &lim);
    }

    #[test]
    fn template_engine_never_panics(s in "\\PC{0,256}") {
        let lim = SafetyLimits {
            max_template_iterations: 1000,
            max_template_depth: 16,
            ..Default::default()
        };
        let filter = TemplateFilter::new(BTreeMap::new(), lim);
        let _ = filter.render(&s);
    }

    #[test]
    fn matcher_and_gjson_never_panic(doc in "\\PC{0,128}", path in "\\PC{0,64}", pat in "\\PC{0,64}") {
        let _ = gjson::get(&doc, &path);
        let _ = Version::parse(&path);
        let _ = VersionRange::parse(&path);
        let _ = match_patterns(doc.as_bytes(), std::slice::from_ref(&pat), 4096);
        if let Ok(v) = serde_json::from_str::<Value>(&doc) {
            let _ = build_matcher(&v);
            let _ = evaluate_expectation(&v, ActualValue::from_string(pat), 4096);
        }
    }

    #[test]
    fn format_and_platform_parsers_never_panic(a in "\\PC{0,256}", b in "\\PC{0,256}") {
        let _ = xml_escape(&a);
        let _ = escape_label(&a);
        let _ = unified_diff(&a, &b);
        let _ = parse_mountinfo(&a);
        let _ = parse_proc_stat_comm(&a);
        let mut ports = std::collections::HashMap::new();
        parse_proc_net(&a, "tcp", false, true, &std::collections::HashMap::new(), &mut ports);
        parse_proc_net(&a, "tcp6", true, true, &std::collections::HashMap::new(), &mut ports);
        if let Ok(rel) = sysctl_key_to_relpath(&a) {
            prop_assert!(!rel.starts_with('/'));
            prop_assert!(!rel.split('/').any(|seg| seg == ".."));
        }
    }

    #[test]
    fn dns_decoder_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..256), qtype in any::<u16>()) {
        let _ = decode_answers(&bytes, 0x1234, qtype);
    }
}
