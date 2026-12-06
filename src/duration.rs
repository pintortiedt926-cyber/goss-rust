use std::time::Duration;

use crate::error::{GossError, Result};

/// Parses a Go `time.ParseDuration` string (e.g. `"0"`, `"500ms"`, `"1.5s"`, `"1m30s"`, `"2h"`).
///
/// Negative durations are rejected because Goss timeouts, sleeps, and cache TTLs are non-negative.
pub fn parse_go_duration(input: &str) -> Result<Duration> {
    let orig = input;
    let s = input.trim();
    if s.is_empty() {
        return Err(GossError::InvalidDuration(
            orig.to_string(),
            "empty duration".into(),
        ));
    }
    if let Some(rest) = s.strip_prefix('-') {
        if rest == "0" {
            return Ok(Duration::ZERO);
        }
        return Err(GossError::InvalidDuration(
            orig.to_string(),
            "negative duration is not supported".into(),
        ));
    }
    let s = s.strip_prefix('+').unwrap_or(s);
    if s == "0" {
        return Ok(Duration::ZERO);
    }

    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut total_ns: u128 = 0;

    while i < bytes.len() {
        let start_num = i;
        let mut int_part: u128 = 0;
        let mut has_int = false;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            has_int = true;
            int_part = int_part
                .checked_mul(10)
                .and_then(|v| v.checked_add(u128::from(bytes[i] - b'0')))
                .ok_or_else(|| GossError::InvalidDuration(orig.into(), "overflow".into()))?;
            i += 1;
        }

        let mut frac_part: u128 = 0;
        let mut frac_scale: u128 = 1;
        let mut has_frac = false;
        if i < bytes.len() && bytes[i] == b'.' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                has_frac = true;
                if frac_scale < 1_000_000_000_000 {
                    frac_part = frac_part * 10 + u128::from(bytes[i] - b'0');
                    frac_scale *= 10;
                }
                i += 1;
            }
        }

        if !has_int && !has_frac {
            return Err(GossError::InvalidDuration(
                orig.into(),
                format!("invalid number at byte {start_num}"),
            ));
        }

        let start_unit = i;
        while i < bytes.len() && !bytes[i].is_ascii_digit() && bytes[i] != b'.' {
            i += 1;
        }
        if start_unit == i {
            return Err(GossError::InvalidDuration(
                orig.into(),
                "missing unit in duration".into(),
            ));
        }
        let unit = &s[start_unit..i];
        let unit_ns: u128 = match unit {
            "ns" => 1,
            "us" | "µs" | "μs" => 1_000,
            "ms" => 1_000_000,
            "s" => 1_000_000_000,
            "m" => 60 * 1_000_000_000,
            "h" => 3600 * 1_000_000_000,
            _ => {
                return Err(GossError::InvalidDuration(
                    orig.into(),
                    format!("unknown unit {unit:?}"),
                ));
            }
        };

        let whole_ns = int_part
            .checked_mul(unit_ns)
            .ok_or_else(|| GossError::InvalidDuration(orig.into(), "overflow".into()))?;
        let frac_ns = (frac_part
            .checked_mul(unit_ns)
            .ok_or_else(|| GossError::InvalidDuration(orig.into(), "overflow".into()))?)
            / frac_scale;

        total_ns = total_ns
            .checked_add(whole_ns)
            .and_then(|v| v.checked_add(frac_ns))
            .ok_or_else(|| GossError::InvalidDuration(orig.into(), "overflow".into()))?;
    }

    let secs = u64::try_from(total_ns / 1_000_000_000)
        .map_err(|_| GossError::InvalidDuration(orig.into(), "overflow".into()))?;
    let nanos = (total_ns % 1_000_000_000) as u32;
    Ok(Duration::new(secs, nanos))
}

/// Formats a `Duration` in Go's `time.Duration.String()` format (e.g. `"0s"`, `"500ms"`, `"1m30s"`).
pub fn format_go_duration(d: Duration) -> String {
    let total_ns = d.as_nanos();
    if total_ns == 0 {
        return "0s".to_string();
    }
    if total_ns < 1_000_000_000 {
        if total_ns < 1_000 {
            return format!("{total_ns}ns");
        }
        if total_ns < 1_000_000 {
            return format_frac(total_ns, 1_000, "µs");
        }
        return format_frac(total_ns, 1_000_000, "ms");
    }

    let mut out = String::new();
    let total_secs = total_ns / 1_000_000_000;
    let rem_ns = total_ns % 1_000_000_000;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;

    if hours > 0 {
        out.push_str(&format!("{hours}h{mins}m"));
    } else if mins > 0 {
        out.push_str(&format!("{mins}m"));
    }
    if rem_ns == 0 {
        out.push_str(&format!("{secs}s"));
    } else {
        out.push_str(&format_frac(
            secs * 1_000_000_000 + rem_ns,
            1_000_000_000,
            "s",
        ));
    }
    out
}

fn format_frac(value: u128, scale: u128, unit: &str) -> String {
    let whole = value / scale;
    let rem = value % scale;
    if rem == 0 {
        return format!("{whole}{unit}");
    }
    let width = match scale {
        1_000 => 3,
        1_000_000 => 6,
        _ => 9,
    };
    let mut frac = format!("{rem:0width$}");
    while frac.ends_with('0') {
        frac.pop();
    }
    format!("{whole}.{frac}{unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_go_durations() {
        assert_eq!(parse_go_duration("0").unwrap(), Duration::ZERO);
        assert_eq!(parse_go_duration("0s").unwrap(), Duration::ZERO);
        assert_eq!(
            parse_go_duration("500ms").unwrap(),
            Duration::from_millis(500)
        );
        assert_eq!(
            parse_go_duration("1.5s").unwrap(),
            Duration::from_millis(1500)
        );
        assert_eq!(parse_go_duration("1m30s").unwrap(), Duration::from_secs(90));
        assert_eq!(
            parse_go_duration("2h3m4.5s").unwrap(),
            Duration::from_millis(7_384_500)
        );
        assert_eq!(
            parse_go_duration("250us").unwrap(),
            Duration::from_micros(250)
        );
        assert_eq!(
            parse_go_duration("250µs").unwrap(),
            Duration::from_micros(250)
        );
        assert_eq!(parse_go_duration("10ns").unwrap(), Duration::from_nanos(10));
        assert_eq!(
            parse_go_duration(".5s").unwrap(),
            Duration::from_millis(500)
        );
        assert!(parse_go_duration("").is_err());
        assert!(parse_go_duration("10").is_err());
        assert!(parse_go_duration("-5s").is_err());
        assert!(parse_go_duration("5d").is_err());
    }

    #[test]
    fn formats_go_durations() {
        assert_eq!(format_go_duration(Duration::ZERO), "0s");
        assert_eq!(format_go_duration(Duration::from_millis(500)), "500ms");
        assert_eq!(format_go_duration(Duration::from_secs(1)), "1s");
        assert_eq!(format_go_duration(Duration::from_millis(1500)), "1.5s");
        assert_eq!(format_go_duration(Duration::from_secs(90)), "1m30s");
        assert_eq!(format_go_duration(Duration::from_secs(3600)), "1h0m0s");
    }
}
