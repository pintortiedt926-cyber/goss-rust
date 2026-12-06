/// Computes a unified diff matching `github.com/pmezard/go-difflib`
/// (`FromFile: "test"`, `ToFile: "actual"`, `Context: 1`).
pub fn unified_diff(expected: &str, actual: &str) -> String {
    let a = split_lines_difflib(expected);
    let b = split_lines_difflib(actual);

    let opcodes = compute_opcodes(&a, &b);
    let groups = group_opcodes(&opcodes, 1);
    if groups.is_empty() {
        return String::new();
    }

    let mut out = String::new();
    let mut started = false;
    for group in groups {
        if !started {
            started = true;
            out.push_str("--- test\n");
            out.push_str("+++ actual\n");
        }
        let first = group[0];
        let last = group[group.len() - 1];
        let file1_range = format_range_unified(first.i1, last.i2);
        let file2_range = format_range_unified(first.j1, last.j2);
        out.push_str(&format!("@@ -{file1_range} +{file2_range} @@\n"));
        for op in group {
            match op.tag {
                Tag::Equal => {
                    for line in &a[op.i1..op.i2] {
                        out.push(' ');
                        out.push_str(line);
                    }
                }
                Tag::Replace | Tag::Delete => {
                    for line in &a[op.i1..op.i2] {
                        out.push('-');
                        out.push_str(line);
                    }
                    if op.tag == Tag::Replace {
                        for line in &b[op.j1..op.j2] {
                            out.push('+');
                            out.push_str(line);
                        }
                    }
                }
                Tag::Insert => {
                    for line in &b[op.j1..op.j2] {
                        out.push('+');
                        out.push_str(line);
                    }
                }
            }
        }
    }
    out
}

/// Reproduces `difflib.SplitLines(s)`: `strings.SplitAfter(s, "\n")` with `"\n"` appended to last element.
fn split_lines_difflib(s: &str) -> Vec<String> {
    let mut lines: Vec<String> = s.split_inclusive('\n').map(String::from).collect();
    if s.is_empty() || s.ends_with('\n') {
        lines.push("\n".to_string());
    } else if let Some(last) = lines.last_mut() {
        last.push('\n');
    }
    lines
}

fn format_range_unified(start: usize, stop: usize) -> String {
    let mut beginning = start + 1;
    let length = stop - start;
    if length == 1 {
        return beginning.to_string();
    }
    if length == 0 {
        beginning = beginning.saturating_sub(1);
    }
    format!("{beginning},{length}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tag {
    Equal,
    Replace,
    Delete,
    Insert,
}

#[derive(Debug, Clone, Copy)]
struct OpCode {
    tag: Tag,
    i1: usize,
    i2: usize,
    j1: usize,
    j2: usize,
}

/// SequenceMatcher-style longest-contiguous-match decomposition (with fallback cap for huge diffs).
fn matching_blocks(a: &[String], b: &[String]) -> Vec<(usize, usize, usize)> {
    // Guard against quadratic blowup on very large strings.
    if a.len().saturating_mul(b.len()) > 4_000_000 {
        return vec![(a.len(), b.len(), 0)];
    }
    let mut blocks = Vec::new();
    let mut queue = vec![(0usize, a.len(), 0usize, b.len())];
    while let Some((alo, ahi, blo, bhi)) = queue.pop() {
        let (i, j, k) = find_longest_match(a, b, alo, ahi, blo, bhi);
        if k > 0 {
            if alo < i && blo < j {
                queue.push((alo, i, blo, j));
            }
            blocks.push((i, j, k));
            if i + k < ahi && j + k < bhi {
                queue.push((i + k, ahi, j + k, bhi));
            }
        }
    }
    blocks.sort_unstable();
    let mut merged: Vec<(usize, usize, usize)> = Vec::new();
    for (i2, j2, k2) in blocks {
        if let Some((i1, j1, k1)) = merged.last_mut()
            && *i1 + *k1 == i2
            && *j1 + *k1 == j2
        {
            *k1 += k2;
            continue;
        }
        merged.push((i2, j2, k2));
    }
    merged.push((a.len(), b.len(), 0));
    merged
}

fn find_longest_match(
    a: &[String],
    b: &[String],
    alo: usize,
    ahi: usize,
    blo: usize,
    bhi: usize,
) -> (usize, usize, usize) {
    let mut best_i = alo;
    let mut best_j = blo;
    let mut best_size = 0usize;

    let blen = bhi - blo;
    let mut prev = vec![0usize; blen + 1];
    let mut curr = vec![0usize; blen + 1];

    for (i, a_item) in a.iter().enumerate().take(ahi).skip(alo) {
        curr.fill(0);
        for (j, b_item) in b.iter().enumerate().take(bhi).skip(blo) {
            if a_item == b_item {
                let k = prev[j - blo] + 1;
                curr[j - blo + 1] = k;
                if k > best_size {
                    best_i = i + 1 - k;
                    best_j = j + 1 - k;
                    best_size = k;
                }
            }
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    (best_i, best_j, best_size)
}

fn compute_opcodes(a: &[String], b: &[String]) -> Vec<OpCode> {
    let mut i = 0;
    let mut j = 0;
    let mut codes = Vec::new();
    for (ai, bj, size) in matching_blocks(a, b) {
        let tag = if i < ai && j < bj {
            Some(Tag::Replace)
        } else if i < ai {
            Some(Tag::Delete)
        } else if j < bj {
            Some(Tag::Insert)
        } else {
            None
        };
        if let Some(tag) = tag {
            codes.push(OpCode {
                tag,
                i1: i,
                i2: ai,
                j1: j,
                j2: bj,
            });
        }
        i = ai + size;
        j = bj + size;
        if size > 0 {
            codes.push(OpCode {
                tag: Tag::Equal,
                i1: ai,
                i2: i,
                j1: bj,
                j2: j,
            });
        }
    }
    codes
}

fn group_opcodes(opcodes: &[OpCode], n: usize) -> Vec<Vec<OpCode>> {
    let mut codes = opcodes.to_vec();
    if codes.is_empty() {
        return Vec::new();
    }
    if codes.len() == 1 && codes[0].tag == Tag::Equal {
        return Vec::new();
    }
    if let Some(first) = codes.first_mut()
        && first.tag == Tag::Equal
    {
        first.i1 = first.i1.max(first.i2.saturating_sub(n));
        first.j1 = first.j1.max(first.j2.saturating_sub(n));
    }
    if let Some(last) = codes.last_mut()
        && last.tag == Tag::Equal
    {
        last.i2 = last.i2.min(last.i1 + n);
        last.j2 = last.j2.min(last.j1 + n);
    }

    let nn = n + n;
    let mut groups = Vec::new();
    let mut group = Vec::new();
    for code in codes {
        let mut c = code;
        if c.tag == Tag::Equal && c.i2 - c.i1 > nn {
            group.push(OpCode {
                tag: Tag::Equal,
                i1: c.i1,
                i2: c.i2.min(c.i1 + n),
                j1: c.j1,
                j2: c.j2.min(c.j1 + n),
            });
            groups.push(group);
            group = Vec::new();
            c.i1 = c.i1.max(c.i2.saturating_sub(n));
            c.j1 = c.j1.max(c.j2.saturating_sub(n));
        }
        group.push(c);
    }
    if !group.is_empty() && !(group.len() == 1 && group[0].tag == Tag::Equal) {
        groups.push(group);
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_go_difflib_single_line() {
        let d = unified_diff("this is a failing test", "this is a test");
        assert_eq!(
            d,
            "--- test\n+++ actual\n@@ -1 +1 @@\n-this is a failing test\n+this is a test\n"
        );
    }

    #[test]
    fn matches_go_difflib_multiline() {
        let d = unified_diff(
            "this is a test1\nthis is a test9\nthis is a test3\n",
            "this is a test1\nthis is a test2\nthis is a test3\n",
        );
        assert_eq!(
            d,
            "--- test\n+++ actual\n@@ -1,3 +1,3 @@\n this is a test1\n-this is a test9\n+this is a test2\n this is a test3\n"
        );
    }
}
