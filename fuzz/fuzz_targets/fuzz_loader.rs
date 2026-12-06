#![no_main]
use libfuzzer_sys::fuzz_target;

use goss_rs::config::{GossConfig, StoreFormat, check_yaml_aliases};
use goss_rs::error::SafetyLimits;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let limits = SafetyLimits {
            max_yaml_aliases: 32,
            ..Default::default()
        };
        let _ = check_yaml_aliases(s, limits.max_yaml_aliases);
        let _ = GossConfig::parse(s, StoreFormat::Yaml, &limits);
        let _ = GossConfig::parse(s, StoreFormat::Json, &limits);
    }
});
