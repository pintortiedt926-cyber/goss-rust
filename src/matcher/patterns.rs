use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read};

use regex::Regex;

/// Default maximum scan token (line) size in bytes (matches upstream `maxScanTokenSize = 1 MiB`).
pub const MAX_SCAN_TOKEN_SIZE: usize = 1024 * 1024;

#[derive(Debug)]
enum Pattern {
    Substring {
        raw: String,
        clean: String,
        inverse: bool,
    },
    Regexp {
        raw: String,
        re: Regex,
        inverse: bool,
    },
}

impl Pattern {
    fn parse(raw: &str) -> Result<Self, String> {
        let is_regex = ((raw.starts_with('/') && raw.len() >= 2)
            || (raw.starts_with("!/") && raw.len() >= 3))
            && raw.ends_with('/');
        if is_regex {
            let (inverse, mut clean) = if let Some(rest) = raw.strip_prefix('!') {
                (true, rest)
            } else {
                (false, raw)
            };
            if let Some(rest) = clean.strip_prefix('\\').or_else(|| clean.strip_prefix('/')) {
                clean = rest;
            }
            if let Some(rest) = clean.strip_suffix('/') {
                clean = rest;
            }
            let re = Regex::new(clean).map_err(|e| format!("error parsing regexp: {e}"))?;
            Ok(Self::Regexp {
                raw: raw.to_string(),
                re,
                inverse,
            })
        } else {
            let inverse = raw.starts_with('!');
            let clean = raw.trim_start_matches(['\\', '/', '!']).to_string();
            Ok(Self::Substring {
                raw: raw.to_string(),
                clean,
                inverse,
            })
        }
    }

    fn matches(&self, line: &str) -> bool {
        match self {
            Self::Substring { clean, .. } => line.contains(clean.as_str()),
            Self::Regexp { re, .. } => re.is_match(line),
        }
    }

    fn raw(&self) -> &str {
        match self {
            Self::Substring { raw, .. } | Self::Regexp { raw, .. } => raw.as_str(),
        }
    }

    fn inverse(&self) -> bool {
        match self {
            Self::Substring { inverse, .. } | Self::Regexp { inverse, .. } => *inverse,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PatternsOutcome {
    pub matched: bool,
    pub found: Vec<String>,
    pub missing: Vec<String>,
}

/// Scans `reader` line-by-line matching upstream `HavePatternsMatcher.Match`.
pub fn match_patterns<R: Read>(
    reader: R,
    elements: &[String],
    max_line_bytes: usize,
) -> Result<PatternsOutcome, String> {
    let mut notfound: Vec<Pattern> = elements
        .iter()
        .map(|s| Pattern::parse(s))
        .collect::<Result<_, _>>()?;

    if notfound.is_empty() {
        return Ok(PatternsOutcome {
            matched: true,
            found: Vec::new(),
            missing: Vec::new(),
        });
    }

    let mut buf_reader = BufReader::new(reader);
    let mut buf = Vec::new();
    let mut found: Vec<String> = Vec::new();

    loop {
        buf.clear();
        let bytes_read = read_line_bounded(&mut buf_reader, &mut buf, max_line_bytes)?;
        if bytes_read == 0 {
            break;
        }
        // Match Go bufio.ScanLines: strip trailing '\n' and optional '\r'.
        if buf.ends_with(b"\n") {
            buf.pop();
            if buf.ends_with(b"\r") {
                buf.pop();
            }
        }
        let line = String::from_utf8_lossy(&buf);

        let mut remaining = Vec::with_capacity(notfound.len());
        for pat in notfound {
            if pat.matches(&line) {
                if !pat.inverse() {
                    found.push(pat.raw().to_string());
                }
            } else {
                remaining.push(pat);
            }
        }
        notfound = remaining;
        if notfound.is_empty() {
            break;
        }
    }

    for pat in notfound {
        if pat.inverse() || pat.raw().is_empty() {
            found.push(pat.raw().to_string());
        }
    }

    if found.len() == elements.len() {
        Ok(PatternsOutcome {
            matched: true,
            found,
            missing: Vec::new(),
        })
    } else {
        let found_set: HashSet<&str> = found.iter().map(String::as_str).collect();
        let missing: Vec<String> = elements
            .iter()
            .filter(|e| !found_set.contains(e.as_str()))
            .cloned()
            .collect();
        Ok(PatternsOutcome {
            matched: false,
            found,
            missing,
        })
    }
}

fn read_line_bounded<R: BufRead>(
    reader: &mut R,
    out: &mut Vec<u8>,
    max_line_bytes: usize,
) -> Result<usize, String> {
    let mut total = 0usize;
    loop {
        let available = reader
            .fill_buf()
            .map_err(|e| format!("failed reading input: {e}"))?;
        if available.is_empty() {
            return Ok(total);
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            // bufio.Scanner allows token length <= max_line_bytes (excluding delimiter).
            let content_len = if pos > 0 && available[pos - 1] == b'\r' {
                pos - 1
            } else {
                pos
            };
            if total + content_len > max_line_bytes {
                return Err("bufio.Scanner: token too long".into());
            }
            out.extend_from_slice(&available[..take]);
            reader.consume(take);
            return Ok(total + take);
        }
        let len = available.len();
        if total + len > max_line_bytes {
            return Err("bufio.Scanner: token too long".into());
        }
        out.extend_from_slice(available);
        reader.consume(len);
        total += len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_positive_negative_regex_and_escaped_patterns() {
        let data = "foo bar\nmoo cow\n!bang\n/slash\n";
        let pats = vec![
            "foo".into(),
            "/^moo.*w$/".into(),
            "!baz".into(),
            "!/^xyz/".into(),
            "\\!bang".into(),
            "\\/slash".into(),
        ];
        let res = match_patterns(data.as_bytes(), &pats, MAX_SCAN_TOKEN_SIZE).unwrap();
        assert!(res.matched);
    }

    #[test]
    fn reports_missing_including_violated_inverse_patterns() {
        let data = "foo bar\nmoo cow\n";
        let pats = vec![
            "fox".into(),
            "/^t.*w$/".into(),
            "!foo".into(),
            "!/^foo/".into(),
        ];
        let res = match_patterns(data.as_bytes(), &pats, MAX_SCAN_TOKEN_SIZE).unwrap();
        assert!(!res.matched);
        assert_eq!(res.missing, pats);
    }

    #[test]
    fn empty_pattern_matches_empty_input() {
        let res = match_patterns(&b""[..], &["".into()], MAX_SCAN_TOKEN_SIZE).unwrap();
        assert!(res.matched);
    }

    #[test]
    fn rejects_overlong_line() {
        let long = "a".repeat(64);
        let err = match_patterns(long.as_bytes(), &["a".into()], 32).unwrap_err();
        assert!(err.contains("token too long"));
    }
}
