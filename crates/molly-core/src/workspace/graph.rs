//! The dependency graph of services: which session names a session waits for.

use std::collections::{BTreeMap, BTreeSet};

/// A cycle through `start`, as the names from `start` back to `start`, or `None`. Only a session
/// being started adds edges, so a new cycle always passes through it.
pub fn cycle_through(start: &str, edges: &BTreeMap<String, Vec<String>>) -> Option<Vec<String>> {
    let mut path = vec![start.to_owned()];
    let mut seen = BTreeSet::new();
    visit(start, start, edges, &mut path, &mut seen).then_some(path)
}

fn visit(
    node: &str,
    start: &str,
    edges: &BTreeMap<String, Vec<String>>,
    path: &mut Vec<String>,
    seen: &mut BTreeSet<String>,
) -> bool {
    for next in edges.get(node).into_iter().flatten() {
        if next == start {
            path.push(next.clone());
            return true;
        }
        if seen.insert(next.clone()) {
            path.push(next.clone());
            if visit(next, start, edges, path, seen) {
                return true;
            }
            path.pop();
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edges(pairs: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        pairs
            .iter()
            .map(|(name, to)| {
                (
                    (*name).to_owned(),
                    to.iter().map(|&dep| dep.to_owned()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn finds_a_cycle_through_the_new_session() {
        let graph = edges(&[("api", &["db"]), ("db", &["cache", "api"]), ("cache", &[])]);

        assert_eq!(
            cycle_through("db", &graph),
            Some(vec!["db".into(), "api".into(), "db".into()])
        );
    }

    #[test]
    fn a_session_that_depends_on_itself_is_a_cycle() {
        let graph = edges(&[("loop", &["loop"])]);

        assert_eq!(
            cycle_through("loop", &graph),
            Some(vec!["loop".into(), "loop".into()])
        );
    }

    #[test]
    fn a_chain_is_not_a_cycle() {
        let graph = edges(&[("web", &["api"]), ("api", &["db"]), ("db", &[])]);

        assert_eq!(cycle_through("web", &graph), None);
    }
}
