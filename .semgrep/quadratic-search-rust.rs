fn bad_iter(keys: &Vec<String>) -> usize {
    let mut hits = 0;
    for key in keys.iter() {
        // ruleid: molly-quadratic-search-in-loop-rust
        if keys.contains(key) {
            hits += 1;
        }
    }
    hits
}

fn bad_position(keys: &Vec<String>) -> Vec<usize> {
    let mut out = Vec::new();
    for key in &keys {
        // ruleid: molly-quadratic-search-in-loop-rust
        if let Some(i) = keys.iter().position(|k| k == key) {
            out.push(i);
        }
    }
    out
}

fn bad_any(items: Vec<u32>) -> bool {
    for item in items {
        // ruleid: molly-quadratic-search-in-loop-rust
        if items.iter().any(|other| *other == item + 1) {
            return true;
        }
    }
    false
}

fn ok_other_collection(keys: &Vec<String>, seen: &Vec<String>) -> usize {
    let mut hits = 0;
    for key in keys.iter() {
        // ok: molly-quadratic-search-in-loop-rust
        if seen.contains(key) {
            hits += 1;
        }
    }
    hits
}

fn ok_hash_set(keys: &Vec<String>) -> usize {
    let set: std::collections::HashSet<&String> = keys.iter().collect();
    let mut hits = 0;
    for key in keys.iter() {
        // ok: molly-quadratic-search-in-loop-rust
        if set.contains(key) {
            hits += 1;
        }
    }
    hits
}

fn ok_search_outside_loop(keys: &Vec<String>) -> bool {
    // ok: molly-quadratic-search-in-loop-rust
    keys.contains(&"a".to_string())
}
