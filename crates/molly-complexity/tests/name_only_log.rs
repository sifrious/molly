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
