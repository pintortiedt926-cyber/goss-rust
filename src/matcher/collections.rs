/// Result of maximum bipartite matching between `expected` matchers (left vertices)
/// and `actual` elements (right vertices).
#[derive(Debug, Clone)]
pub struct BipartiteMatch {
    pub missing_expected_indices: Vec<usize>,
    pub found_expected_indices: Vec<usize>,
    pub extra_actual_indices: Vec<usize>,
}

/// Computes a maximum cardinality bipartite matching between `num_expected` matchers
/// and `num_actual` elements using Kuhn's augmenting-path algorithm.
///
/// `edges[e]` lists the indices `a` in `0..num_actual` that satisfy expected matcher `e`.
pub fn max_bipartite_match(
    num_expected: usize,
    num_actual: usize,
    edges: &[Vec<usize>],
) -> BipartiteMatch {
    let mut match_actual: Vec<Option<usize>> = vec![None; num_actual];
    let mut match_expected: Vec<Option<usize>> = vec![None; num_expected];

    for e in 0..num_expected {
        let mut visited = vec![false; num_actual];
        let _ = augment(
            e,
            edges,
            &mut visited,
            &mut match_actual,
            &mut match_expected,
        );
    }

    let mut missing_expected_indices = Vec::new();
    let mut found_expected_indices = Vec::new();
    for (e, m) in match_expected.iter().enumerate() {
        if m.is_some() {
            found_expected_indices.push(e);
        } else {
            missing_expected_indices.push(e);
        }
    }

    let mut extra_actual_indices = Vec::new();
    for (a, m) in match_actual.iter().enumerate() {
        if m.is_none() {
            extra_actual_indices.push(a);
        }
    }

    BipartiteMatch {
        missing_expected_indices,
        found_expected_indices,
        extra_actual_indices,
    }
}

fn augment(
    e: usize,
    edges: &[Vec<usize>],
    visited: &mut [bool],
    match_actual: &mut [Option<usize>],
    match_expected: &mut [Option<usize>],
) -> bool {
    for &a in &edges[e] {
        if visited[a] {
            continue;
        }
        visited[a] = true;
        let can_assign = match match_actual[a] {
            None => true,
            Some(prev_e) => augment(prev_e, edges, visited, match_actual, match_expected),
        };
        if can_assign {
            match_actual[a] = Some(e);
            match_expected[e] = Some(a);
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_overlapping_matchers_and_duplicates() {
        // expected: [matches 0 or 1, matches 0] -> should match (0->1, 1->0)
        let res = max_bipartite_match(2, 2, &[vec![0, 1], vec![0]]);
        assert!(res.missing_expected_indices.is_empty());
        assert!(res.extra_actual_indices.is_empty());

        // duplicates: expected ["g1","g2","g2","g4"], actual ["g1","g2","g3"]
        let res = max_bipartite_match(4, 3, &[vec![0], vec![1], vec![1], vec![]]);
        assert_eq!(res.missing_expected_indices, vec![2, 3]);
        assert_eq!(res.found_expected_indices, vec![0, 1]);
        assert_eq!(res.extra_actual_indices, vec![2]);
    }
}
