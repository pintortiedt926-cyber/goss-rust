use std::cmp::Ordering;

/// Strict SemVer 2.0 version matching `github.com/blang/semver/v4`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Vec<PrereleaseIdent>,
    pub build: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrereleaseIdent {
    Numeric(u64),
    Alpha(String),
}

impl Ord for PrereleaseIdent {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::Alpha(_)) => Ordering::Less,
            (Self::Alpha(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::Alpha(a), Self::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PrereleaseIdent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then_with(|| self.minor.cmp(&other.minor))
            .then_with(|| self.patch.cmp(&other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Version {
    pub fn parse(input: &str) -> Result<Self, String> {
        if input.is_empty() {
            return Err("version string empty".into());
        }
        let (without_build, build) = match input.split_once('+') {
            Some((left, right)) => {
                if right.is_empty() {
                    return Err("empty build metadata".into());
                }
                let mut parts = Vec::new();
                for part in right.split('.') {
                    if part.is_empty()
                        || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    {
                        return Err(format!("invalid build metadata identifier: {part:?}"));
                    }
                    parts.push(part.to_string());
                }
                (left, parts)
            }
            None => (input, Vec::new()),
        };

        let (core, pre) = match without_build.split_once('-') {
            Some((left, right)) => {
                if right.is_empty() {
                    return Err("empty prerelease".into());
                }
                let mut idents = Vec::new();
                for part in right.split('.') {
                    if part.is_empty()
                        || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    {
                        return Err(format!("invalid prerelease identifier: {part:?}"));
                    }
                    if part.bytes().all(|b| b.is_ascii_digit()) {
                        if part.len() > 1 && part.starts_with('0') {
                            return Err(format!("leading zero in prerelease identifier: {part:?}"));
                        }
                        let num = part
                            .parse::<u64>()
                            .map_err(|_| format!("numeric overflow in prerelease: {part:?}"))?;
                        idents.push(PrereleaseIdent::Numeric(num));
                    } else {
                        idents.push(PrereleaseIdent::Alpha(part.to_string()));
                    }
                }
                (left, idents)
            }
            None => (without_build, Vec::new()),
        };

        let mut nums = core.split('.');
        let major_s = nums.next().ok_or("missing major version")?;
        let minor_s = nums.next().ok_or("missing minor version")?;
        let patch_s = nums.next().ok_or("missing patch version")?;
        if nums.next().is_some() {
            return Err("more than 3 version components".into());
        }

        let major = parse_num_ident(major_s)?;
        let minor = parse_num_ident(minor_s)?;
        let patch = parse_num_ident(patch_s)?;

        Ok(Self {
            major,
            minor,
            patch,
            pre,
            build,
        })
    }

    pub fn parse_tolerant(input: &str) -> Result<Self, String> {
        let s = input.trim().trim_start_matches('v');
        if let Ok(v) = Self::parse(s) {
            return Ok(v);
        }
        let (without_build, build_part) = match s.split_once('+') {
            Some((l, r)) => (l, Some(r)),
            None => (s, None),
        };
        let (core, pre_part) = match without_build.split_once('-') {
            Some((l, r)) => (l, Some(r)),
            None => (without_build, None),
        };
        let parts: Vec<&str> = core.split('.').collect();
        let norm = match parts.len() {
            1 => format!("{}.0.0", parts[0]),
            2 => format!("{}.{}.0", parts[0], parts[1]),
            _ => core.to_string(),
        };
        let mut full = norm;
        if let Some(p) = pre_part {
            full.push('-');
            full.push_str(p);
        }
        if let Some(b) = build_part {
            full.push('+');
            full.push_str(b);
        }
        Self::parse(&full)
    }
}

fn parse_num_ident(s: &str) -> Result<u64, String> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("invalid numeric version component: {s:?}"));
    }
    if s.len() > 1 && s.starts_with('0') {
        return Err(format!("leading zero in version component: {s:?}"));
    }
    s.parse::<u64>()
        .map_err(|_| format!("numeric overflow in version component: {s:?}"))
}

#[derive(Debug, Clone)]
enum Comparator {
    Any,
    Eq(Version),
    Ne(Version),
    Gt(Version),
    Ge(Version),
    Lt(Version),
    Le(Version),
    WildcardMajor(u64),
    WildcardMinor(u64, u64),
    NotWildcardMajor(u64),
    NotWildcardMinor(u64, u64),
}

impl Comparator {
    fn matches(&self, v: &Version) -> bool {
        match self {
            Self::Any => true,
            Self::Eq(t) => v.cmp(t) == Ordering::Equal,
            Self::Ne(t) => v.cmp(t) != Ordering::Equal,
            Self::Gt(t) => v.cmp(t) == Ordering::Greater,
            Self::Ge(t) => v.cmp(t) != Ordering::Less,
            Self::Lt(t) => v.cmp(t) == Ordering::Less,
            Self::Le(t) => v.cmp(t) != Ordering::Greater,
            Self::WildcardMajor(maj) => v.major == *maj,
            Self::WildcardMinor(maj, min) => v.major == *maj && v.minor == *min,
            Self::NotWildcardMajor(maj) => v.major != *maj,
            Self::NotWildcardMinor(maj, min) => !(v.major == *maj && v.minor == *min),
        }
    }
}

/// Disjunction (`||`) of conjunctions (space-separated) matching `blang/semver/v4.Range`.
#[derive(Debug, Clone)]
pub struct VersionRange {
    or_groups: Vec<Vec<Comparator>>,
}

impl VersionRange {
    pub fn parse(input: &str) -> Result<Self, String> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err("empty range".into());
        }
        let mut or_groups = Vec::new();
        for branch in trimmed.split("||") {
            let branch = branch.trim();
            if branch.is_empty() {
                return Err(format!("empty OR clause in range: {input:?}"));
            }
            let comps = parse_and_branch(branch)?;
            if comps.is_empty() {
                return Err(format!("empty comparator group in range: {input:?}"));
            }
            or_groups.push(comps);
        }
        Ok(Self { or_groups })
    }

    pub fn matches(&self, v: &Version) -> bool {
        self.or_groups
            .iter()
            .any(|group| group.iter().all(|c| c.matches(v)))
    }
}

fn is_wildcard(s: &str) -> bool {
    matches!(s, "x" | "X" | "*")
}

fn tokenize_branch(branch: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = branch.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && (chars[i].is_whitespace() || chars[i] == ',') {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let two = if i + 1 < chars.len() {
            Some((chars[i], chars[i + 1]))
        } else {
            None
        };
        if matches!(two, Some(('>', '=') | ('<', '=') | ('=', '=') | ('!', '='))) {
            tokens.push(format!("{}{}", chars[i], chars[i + 1]));
            i += 2;
        } else if matches!(chars[i], '>' | '<' | '=' | '!' | '~' | '^') {
            tokens.push(chars[i].to_string());
            i += 1;
        } else if chars[i] == '-'
            && i + 1 < chars.len()
            && chars[i + 1].is_whitespace()
            && !tokens.is_empty()
        {
            tokens.push("-".to_string());
            i += 1;
        } else {
            let start = i;
            while i < chars.len() && !chars[i].is_whitespace() && chars[i] != ',' {
                i += 1;
            }
            tokens.push(chars[start..i].iter().collect());
        }
    }
    tokens
}

fn parse_and_branch(branch: &str) -> Result<Vec<Comparator>, String> {
    let tokens = tokenize_branch(branch);
    let mut comps = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i].as_str();
        // Hyphen range: A - B
        if i + 2 < tokens.len() && tokens[i + 1] == "-" {
            let lo = Version::parse_tolerant(tok)?;
            let hi_str = tokens[i + 2].as_str();
            let hi_parts: Vec<&str> = hi_str.split('.').collect();
            comps.push(Comparator::Ge(lo));
            if hi_parts.len() == 1 && !hi_str.contains(['-', '+']) {
                let maj = parse_num_ident(hi_parts[0])?;
                comps.push(Comparator::Lt(Version {
                    major: maj.saturating_add(1),
                    minor: 0,
                    patch: 0,
                    pre: Vec::new(),
                    build: Vec::new(),
                }));
            } else if hi_parts.len() == 2 && !hi_str.contains(['-', '+']) {
                let maj = parse_num_ident(hi_parts[0])?;
                let min = parse_num_ident(hi_parts[1])?;
                comps.push(Comparator::Lt(Version {
                    major: maj,
                    minor: min.saturating_add(1),
                    patch: 0,
                    pre: Vec::new(),
                    build: Vec::new(),
                }));
            } else {
                comps.push(Comparator::Le(Version::parse(hi_str)?));
            }
            i += 3;
            continue;
        }

        let (op, ver_str) = match tok {
            ">" | ">=" | "<" | "<=" | "=" | "==" | "!" | "!=" | "~" | "^" => {
                i += 1;
                if i >= tokens.len() {
                    return Err(format!("operator {tok:?} missing version operand"));
                }
                (tok, tokens[i].as_str())
            }
            _ => ("", tok),
        };
        i += 1;

        let ver_clean = ver_str.trim_start_matches('v');
        if is_wildcard(ver_clean) {
            match op {
                "" | "=" | "==" | ">=" | "<=" => comps.push(Comparator::Any),
                _ => return Err(format!("invalid operator {op:?} with wildcard")),
            }
            continue;
        }

        // Check wildcard form: 1.x, 1.2.x, 1.x.x
        let dot_parts: Vec<&str> = ver_clean.split('.').collect();
        if dot_parts.iter().any(|p| is_wildcard(p)) {
            match dot_parts.as_slice() {
                [maj, w] if is_wildcard(w) => {
                    let m = parse_num_ident(maj)?;
                    push_wildcard_major(&mut comps, op, m)?;
                }
                [maj, w1, w2] if is_wildcard(w1) && is_wildcard(w2) => {
                    let m = parse_num_ident(maj)?;
                    push_wildcard_major(&mut comps, op, m)?;
                }
                [maj, min, w] if is_wildcard(w) => {
                    let ma = parse_num_ident(maj)?;
                    let mi = parse_num_ident(min)?;
                    push_wildcard_minor(&mut comps, op, ma, mi)?;
                }
                _ => return Err(format!("invalid wildcard version: {ver_str:?}")),
            }
            continue;
        }

        match op {
            "" | "=" | "==" => comps.push(Comparator::Eq(Version::parse(ver_clean)?)),
            "!" | "!=" => comps.push(Comparator::Ne(Version::parse(ver_clean)?)),
            ">" => comps.push(Comparator::Gt(Version::parse(ver_clean)?)),
            ">=" => comps.push(Comparator::Ge(Version::parse(ver_clean)?)),
            "<" => comps.push(Comparator::Lt(Version::parse(ver_clean)?)),
            "<=" => comps.push(Comparator::Le(Version::parse(ver_clean)?)),
            "~" => {
                let v = Version::parse_tolerant(ver_clean)?;
                let upper = if dot_parts.len() == 1 {
                    Version {
                        major: v.major.saturating_add(1),
                        minor: 0,
                        patch: 0,
                        pre: Vec::new(),
                        build: Vec::new(),
                    }
                } else {
                    Version {
                        major: v.major,
                        minor: v.minor.saturating_add(1),
                        patch: 0,
                        pre: Vec::new(),
                        build: Vec::new(),
                    }
                };
                comps.push(Comparator::Ge(v));
                comps.push(Comparator::Lt(upper));
            }
            "^" => {
                let v = Version::parse_tolerant(ver_clean)?;
                let upper = if v.major > 0 {
                    Version {
                        major: v.major.saturating_add(1),
                        minor: 0,
                        patch: 0,
                        pre: Vec::new(),
                        build: Vec::new(),
                    }
                } else if v.minor > 0 {
                    Version {
                        major: 0,
                        minor: v.minor.saturating_add(1),
                        patch: 0,
                        pre: Vec::new(),
                        build: Vec::new(),
                    }
                } else {
                    Version {
                        major: 0,
                        minor: 0,
                        patch: v.patch.saturating_add(1),
                        pre: Vec::new(),
                        build: Vec::new(),
                    }
                };
                comps.push(Comparator::Ge(v));
                comps.push(Comparator::Lt(upper));
            }
            _ => return Err(format!("unsupported operator: {op:?}")),
        }
    }
    Ok(comps)
}

fn push_wildcard_major(comps: &mut Vec<Comparator>, op: &str, maj: u64) -> Result<(), String> {
    match op {
        "" | "=" | "==" => comps.push(Comparator::WildcardMajor(maj)),
        "!" | "!=" => comps.push(Comparator::NotWildcardMajor(maj)),
        ">" => comps.push(Comparator::Ge(Version {
            major: maj.saturating_add(1),
            minor: 0,
            patch: 0,
            pre: Vec::new(),
            build: Vec::new(),
        })),
        ">=" => comps.push(Comparator::Ge(Version {
            major: maj,
            minor: 0,
            patch: 0,
            pre: Vec::new(),
            build: Vec::new(),
        })),
        "<" => comps.push(Comparator::Lt(Version {
            major: maj,
            minor: 0,
            patch: 0,
            pre: Vec::new(),
            build: Vec::new(),
        })),
        "<=" => comps.push(Comparator::Lt(Version {
            major: maj.saturating_add(1),
            minor: 0,
            patch: 0,
            pre: Vec::new(),
            build: Vec::new(),
        })),
        _ => return Err(format!("unsupported operator {op:?} for wildcard")),
    }
    Ok(())
}

fn push_wildcard_minor(
    comps: &mut Vec<Comparator>,
    op: &str,
    maj: u64,
    min: u64,
) -> Result<(), String> {
    match op {
        "" | "=" | "==" => comps.push(Comparator::WildcardMinor(maj, min)),
        "!" | "!=" => comps.push(Comparator::NotWildcardMinor(maj, min)),
        ">" => comps.push(Comparator::Ge(Version {
            major: maj,
            minor: min.saturating_add(1),
            patch: 0,
            pre: Vec::new(),
            build: Vec::new(),
        })),
        ">=" => comps.push(Comparator::Ge(Version {
            major: maj,
            minor: min,
            patch: 0,
            pre: Vec::new(),
            build: Vec::new(),
        })),
        "<" => comps.push(Comparator::Lt(Version {
            major: maj,
            minor: min,
            patch: 0,
            pre: Vec::new(),
            build: Vec::new(),
        })),
        "<=" => comps.push(Comparator::Lt(Version {
            major: maj,
            minor: min.saturating_add(1),
            patch: 0,
            pre: Vec::new(),
            build: Vec::new(),
        })),
        _ => return Err(format!("unsupported operator {op:?} for wildcard")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_upstream_semver_cases() {
        let r_ge = VersionRange::parse(">= 4.0.0").unwrap();
        let r_lt = VersionRange::parse("< 4.0.0").unwrap();
        let rc = Version::parse("4.0.0-rc1").unwrap();
        assert!(!r_ge.matches(&rc));
        assert!(r_lt.matches(&rc));

        assert!(Version::parse("4.4.019-1").is_err());
        assert!(Version::parse("4.4.019+build+build2").is_err());
        let b = Version::parse("4.1.0+build").unwrap();
        assert!(VersionRange::parse("> 4.0.0").unwrap().matches(&b));

        let r_or = VersionRange::parse(">=1.0.0 <2.0.0 || >=3.1.x").unwrap();
        assert!(r_or.matches(&Version::parse("1.5.0").unwrap()));
        assert!(!r_or.matches(&Version::parse("2.0.0").unwrap()));
        assert!(r_or.matches(&Version::parse("3.1.9").unwrap()));

        let r_ne = VersionRange::parse("!1.2.x").unwrap();
        assert!(!r_ne.matches(&Version::parse("1.2.3").unwrap()));
        assert!(r_ne.matches(&Version::parse("1.3.0").unwrap()));
    }
}
