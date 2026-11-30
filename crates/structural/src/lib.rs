//! Structural equation matching shared by the compiler and document equation analysis.
use std::collections::VecDeque;

/// Match each equation to a distinct variable, preferring the lowest-priority free endpoint.
/// Candidates keep source order when priorities tie. A path can reassign earlier equations.
/// Returns the first equation for which no augmenting path exists.
pub fn match_rows<P: Ord>(rows: &[Vec<usize>], priority: &[P]) -> Result<Vec<usize>, usize> {
    let variables = priority.len();
    let mut owners = vec![None; variables];
    let mut matched = vec![None; rows.len()];
    let mut visited = vec![None; variables];
    let mut parent = vec![0; variables];
    for start in 0..rows.len() {
        let mut queue = VecDeque::from([start]);
        let mut best = None;
        while let Some(row) = queue.pop_front() {
            for &v in &rows[row] {
                if visited[v] == Some(start) {
                    continue;
                }
                visited[v] = Some(start);
                parent[v] = row;
                match owners[v] {
                    Some(previous) => queue.push_back(previous),
                    None if best.is_none_or(|b| priority[v] < priority[b]) => best = Some(v),
                    None => {}
                }
            }
        }
        let mut free = best.ok_or(start)?;
        loop {
            let row = parent[free];
            owners[free] = Some(row);
            match matched[row].replace(free) {
                Some(previous) => free = previous,
                None => break,
            }
        }
    }
    Ok(matched.into_iter().map(Option::unwrap).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reassigns_earlier_rows_and_preserves_source_order_ties() {
        assert_eq!(match_rows(&[vec![0, 1], vec![0]], &[0, 0]), Ok(vec![1, 0]));
        assert_eq!(match_rows(&[vec![1, 0]], &[0, 0]), Ok(vec![1]));
        assert_eq!(match_rows(&[vec![0, 1]], &[1, 0]), Ok(vec![1]));
        assert_eq!(match_rows(&[vec![0], vec![0]], &[0]), Err(1));
    }
}
