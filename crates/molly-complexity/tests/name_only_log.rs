//! `aggregate_name_only_log` against `src/Complexity/Support/NameOnlyLogParser.php` on main.
//! Each case's expected value is what the PHP class returned for the same input (Dec 8, 2026).

use molly_complexity::{FileTouches, LogAggregate, aggregate_name_only_log};

fn file(path: &str, touches: usize, authors: &[&str]) -> FileTouches {
    FileTouches {
        path: path.to_string(),
        touches,
        authors: authors.iter().map(|author| author.to_string()).collect(),
    }
}

#[test]
fn php_case_0() {
    assert_eq!(
        aggregate_name_only_log(""),
        LogAggregate {
            commits: 0,
            per_file: vec![],
        }
    );
}

#[test]
fn php_case_1() {
    assert_eq!(
        aggregate_name_only_log("@alice\nsrc/a.php\nsrc/b.php\n\n@bob\nsrc/a.php\n"),
        LogAggregate {
            commits: 2,
            per_file: vec![
                file("src/a.php", 2, &["alice", "bob"]),
                file("src/b.php", 1, &["alice"])
            ],
        }
    );
}

#[test]
fn php_case_2() {
    assert_eq!(
        aggregate_name_only_log("@alice\r\nsrc/a.php\r\n\r\n@alice\r\nsrc/a.php\r\r\n"),
        LogAggregate {
            commits: 2,
            per_file: vec![file("src/a.php", 2, &["alice"])],
        }
    );
}

#[test]
fn php_case_3() {
    assert_eq!(
        aggregate_name_only_log("orphan.txt\n@x\n"),
        LogAggregate {
            commits: 1,
            per_file: vec![file("orphan.txt", 1, &[""])],
        }
    );
}

#[test]
fn php_case_4() {
    assert_eq!(
        aggregate_name_only_log("@\nfile\n"),
        LogAggregate {
            commits: 1,
            per_file: vec![file("file", 1, &[""])],
        }
    );
}

#[test]
fn php_case_5() {
    assert_eq!(
        aggregate_name_only_log("\n\n@a\nf\n"),
        LogAggregate {
            commits: 1,
            per_file: vec![file("f", 1, &["a"])],
        }
    );
}

#[test]
fn php_case_6() {
    assert_eq!(
        aggregate_name_only_log("@a\n@b\nf\n"),
        LogAggregate {
            commits: 2,
            per_file: vec![file("f", 1, &["b"])],
        }
    );
}

#[test]
fn php_case_7() {
    assert_eq!(
        aggregate_name_only_log("@a\nz.txt\nb.txt\n@b\nb.txt\nz.txt\n"),
        LogAggregate {
            commits: 2,
            per_file: vec![file("z.txt", 2, &["a", "b"]), file("b.txt", 2, &["a", "b"])],
        }
    );
}

#[test]
fn php_case_8() {
    assert_eq!(
        aggregate_name_only_log("@a\n src/x.php\nx.php  \n\r\n"),
        LogAggregate {
            commits: 1,
            per_file: vec![file(" src/x.php", 1, &["a"]), file("x.php  ", 1, &["a"])],
        }
    );
}

/// The straightforward quadratic version, as the reference for the large-log test.
fn naive(output: &str) -> LogAggregate {
    let mut commits = 0;
    let mut marker = String::new();
    let mut per_file: Vec<FileTouches> = Vec::new();
    for raw in output.split('\n') {
        let line = raw.trim_end_matches('\r');
        if raw.is_empty() || line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('@') {
            commits += 1;
            marker = rest.to_string();
            continue;
        }
        let at = match per_file.iter().position(|f| f.path == line) {
            Some(at) => at,
            None => {
                per_file.push(FileTouches {
                    path: line.to_string(),
                    touches: 0,
                    authors: Vec::new(),
                });
                per_file.len() - 1
            }
        };
        per_file[at].touches += 1;
        if !per_file[at].authors.contains(&marker) {
            per_file[at].authors.push(marker.clone());
        }
    }
    LogAggregate { commits, per_file }
}

/// 20,000 distinct files over 17,000 commits and 40 markers: the result matches the
/// reference, and it is several times faster than it.
#[test]
fn a_log_with_twenty_thousand_files_matches_the_reference_and_is_fast() {
    let mut log = String::new();
    let mut state = 12_345u64;
    for commit in 0..17_000 {
        log.push_str(&format!("@author{}\r\n", commit % 40));
        for _ in 0..6 {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            log.push_str(&format!("src/file{:05}.php\n", (state >> 40) % 20_000));
        }
        log.push('\n');
    }

    let started = std::time::Instant::now();
    let fast = aggregate_name_only_log(&log);
    let elapsed = started.elapsed();

    let started = std::time::Instant::now();
    let reference = naive(&log);
    let naive_elapsed = started.elapsed();

    assert_eq!(fast, reference);
    assert!(
        fast.per_file.len() > 19_000,
        "{} files",
        fast.per_file.len()
    );
    // Relative to the quadratic reference, so a loaded machine slows both and the check
    // still holds. Measured in a debug build: fast 0.11 s, naive 6.2 s (about 50x).
    assert!(
        elapsed * 5 < naive_elapsed,
        "fast {elapsed:?} is not 5x faster than naive {naive_elapsed:?}"
    );
}
