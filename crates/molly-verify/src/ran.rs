//! What the test programs of one `cargo test` ran. A protected file cannot change, so a program
//! that has the file in it and left none of its tests out ran all of them.

use crate::hints::{calls_a_macro, has_a_condition, test_names};

/// What one test program did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Program {
    /// The source files in it. The first one is its root.
    pub sources: Vec<String>,
    /// The names of the tests that it reported as `ok`.
    pub passed: Vec<String>,
    /// The names of the tests that it skipped because of `#[ignore]`.
    pub ignored: Vec<String>,
    /// How many tests the words of the command left out, from its last line. `None` when it has
    /// no last line, or one with other numbers than the lines before it.
    pub left_out: Option<usize>,
}

/// What became of the tests in one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ran {
    /// These tests passed, and no test of the file was ignored or left out.
    Passed(Vec<String>),
    /// These tests did not pass. An empty list when nobody knows their names.
    Not(Vec<String>),
    /// No test program has the file in it.
    Nowhere,
    /// Nobody can say it, with the reason.
    Unknown(String),
}

/// The number in the first line of a test program: `running 3 tests`.
fn number_of_tests(line: &str) -> Option<usize> {
    let rest = line.strip_prefix("running ")?;
    let (number, word) = rest.split_once(' ')?;
    if word != "test" && word != "tests" {
        return None;
    }
    number.parse::<usize>().ok()
}

/// The name and the result in `test name ... ok`.
fn report(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("test ")?;
    let (name, result) = rest.rsplit_once(" ... ")?;
    let name = name.strip_suffix(" - should panic").unwrap_or(name);
    Some((name, result))
}

/// The number of tests that were left out, from the last line of a program that had to run
/// `number` tests. `None` when not all of them passed or were among the `ignored` ones.
fn left_out(line: &str, number: usize, ignored: usize) -> Option<usize> {
    let passed = number.checked_sub(ignored)?;
    let prefix =
        format!("test result: ok. {passed} passed; 0 failed; {ignored} ignored; 0 measured; ");
    let rest = line.strip_prefix(prefix.as_str())?;
    let (num_str, after) = rest.split_once(' ')?;
    let _ = after.strip_prefix("filtered out")?;
    num_str.parse::<usize>().ok()
}

/// What each program did that printed a first line, in their order, without its source files.
fn blocks(stdout: &str) -> Vec<Program> {
    let mut programs: Vec<Program> = Vec::new();
    let mut current: Option<Program> = None;
    let mut number: usize = 0;
    for line in stdout.lines() {
        if let Some(n) = number_of_tests(line) {
            if let Some(prog) = current.take() {
                programs.push(prog);
            }
            current = Some(Program::default());
            number = n;
            continue;
        }
        let mut prog = match current.take() {
            None => continue,
            Some(p) => p,
        };
        if let Some((name, result)) = report(line) {
            if result == "ok" {
                prog.passed.push(name.to_owned());
            } else if result.starts_with("ignored") {
                prog.ignored.push(name.to_owned());
            }
            current = Some(prog);
            continue;
        }
        if let Some(left) = left_out(line, number, prog.ignored.len()) {
            prog.left_out = Some(left);
            programs.push(prog);
            continue;
        }
        current = Some(prog);
    }
    if let Some(prog) = current {
        programs.push(prog);
    }
    programs
}

/// Whether a name in this part has a space, or with `want` as `false`, whether one has none. Only the
/// name of a doc test has a space.
fn part_names_have_space(part: &Program, want: bool) -> bool {
    part.passed
        .iter()
        .chain(part.ignored.iter())
        .any(|name| name.contains(' ') == want)
}

/// What the `listed` programs did, each with its source files. After them come the doc tests of
/// `documents` crates. `None` when nobody can say which part of the output belongs to which
/// program.
pub(crate) fn programs(
    stdout: &str,
    listed: &[Vec<String>],
    documents: usize,
) -> Option<Vec<Program>> {
    let parts = blocks(stdout);
    let n_programs = listed.len();
    if parts.len() < n_programs + documents {
        return None;
    }
    if documents == 0 && parts.len() != n_programs {
        return None;
    }
    if parts
        .iter()
        .take(n_programs)
        .any(|part| part_names_have_space(part, true))
    {
        return None;
    }
    if parts
        .iter()
        .skip(n_programs)
        .any(|part| part_names_have_space(part, false))
    {
        return None;
    }
    let mut result = Vec::new();
    for (sources, part) in listed.iter().zip(parts.iter().take(n_programs)) {
        let mut p = part.clone();
        p.sources = sources.clone();
        result.push(p);
    }
    Some(result)
}

/// How the names of the tests in `file` begin, in a program with this root: `a::b::`.
fn module(file: &str, root: &str) -> String {
    if file == root {
        return String::new();
    }
    let below = root
        .rsplit_once('/')
        .and_then(|(dir, _)| file.strip_prefix(&format!("{dir}/")))
        .unwrap_or(file);
    let without_rs = below.strip_suffix(".rs").unwrap_or(below);
    let without_mod = without_rs.strip_suffix("/mod").unwrap_or(without_rs);
    format!("{}::", without_mod.replace('/', "::"))
}

/// The tests in `file` among `names`. A test is in the file with the longest module path that its
/// name begins with. The first of the `sources` is the root of the program.
fn tests_in(file: &str, names: &[String], sources: &[String]) -> Vec<String> {
    let Some(root) = sources.first() else {
        return Vec::new();
    };
    names
        .iter()
        .filter(|name| {
            sources
                .iter()
                .filter(|source| name.starts_with(&module(source, root)))
                .max_by_key(|source| module(source, root).len())
                .is_some_and(|best| best == file)
        })
        .cloned()
        .collect()
}

/// What became of the tests in `file`, for a command that chooses its tests by `words`. When
/// more than one program has the file, the answer is the one that says most.
pub(crate) fn ran(file: &str, programs: &[Program], words: Option<&[String]>) -> Ran {
    programs
        .iter()
        .filter(|program| program.sources.iter().any(|source| source == file))
        .map(|program| ran_in(file, program, words))
        .max_by_key(|answer| match answer {
            Ran::Not(_) => 5,
            Ran::Passed(tests) if !tests.is_empty() => 4,
            Ran::Unknown(_) => 3,
            Ran::Passed(_) => 2,
            Ran::Nowhere => 1,
        })
        .unwrap_or(Ran::Nowhere)
}

/// What became of the tests in `file` in a program that has it.
fn ran_in(file: &str, program: &Program, words: Option<&[String]>) -> Ran {
    let Some(left_out) = program.left_out else {
        return Ran::Not(tests_in(file, &program.ignored, &program.sources));
    };
    let not = tests_in(file, &program.ignored, &program.sources);
    if !not.is_empty() {
        return Ran::Not(not);
    }
    if left_out > 0 {
        let Some(root) = program.sources.first() else {
            return Ran::Nowhere;
        };
        let module = module(file, root);
        let all_chosen = words.is_some_and(|words| {
            !module.is_empty() && words.iter().any(|word| module.contains(word))
        });
        if !all_chosen {
            return Ran::Unknown(format!("tests left out in its program: {left_out}"));
        }
    }
    Ran::Passed(tests_in(file, &program.passed, &program.sources))
}

/// The options of `cargo test` that take the next word.
const WITH_A_WORD: &str = "-p --package --exclude --bin --example --test --bench -F --features -j --jobs --profile --target --target-dir -m --manifest-path --message-format --color --config --lockfile-path -Z -C";

/// The options of a test program that choose no test.
const CHOOSE_NOTHING: &str = "--nocapture --no-capture --show-output --test-threads";

/// The words by which a command chooses its tests: a test runs when one of them is in its name.
/// `None` when an option after `--` can choose too, such as `--skip`.
pub(crate) fn chosen(cmd: &[String]) -> Option<Vec<String>> {
    let mut words = cmd.iter().skip_while(|w| w.as_str() != "test").skip(1);
    let mut chosen = Vec::new();
    let mut after = false;
    while let Some(word) = words.next() {
        let word = word.as_str();
        let option = word.split_once('=').map_or(word, |(o, _)| o);
        if word == "--" {
            after = true;
        } else if !after && word.starts_with('-') && WITH_A_WORD.split(' ').any(|o| o == word) {
            let _ = words.next();
        } else if !after && !word.starts_with('-') {
            chosen.push(word.to_owned());
        } else if after && word.starts_with('-') && !CHOOSE_NOTHING.split(' ').any(|o| o == option)
        {
            return None;
        } else if after && option == "--test-threads" && !word.contains('=') {
            let _ = words.next();
        } else if after && !word.starts_with('-') {
            chosen.push(word.to_owned());
        }
    }
    Some(chosen)
}

/// What became of the tests in a file, after a look at its source. `None` when it has no test that
/// anybody can see. A macro counts as a test in a file that `has_to_run`.
///
/// The source can only take something away: the answer is `Passed` only when `ran` is.
pub(crate) fn doubt(ran: Ran, source: &str, has_to_run: bool) -> Option<Ran> {
    let names = test_names(source);
    let has_sign = !names.is_empty() || (has_to_run && calls_a_macro(source));
    match ran {
        Ran::Not(tests) if tests.is_empty() => Some(Ran::Not(names)),
        Ran::Not(tests) => Some(Ran::Not(tests)),
        Ran::Nowhere if !names.is_empty() => Some(Ran::Not(names)),
        Ran::Nowhere if has_to_run && calls_a_macro(source) => {
            Some(Ran::Unknown("it is in no test program".to_owned()))
        }
        Ran::Nowhere => None,
        Ran::Unknown(reason) if has_sign => Some(Ran::Unknown(reason)),
        Ran::Unknown(_) => None,
        Ran::Passed(tests) if tests.is_empty() && has_sign => Some(Ran::Unknown(
            "no test ran under the name of its module".to_owned(),
        )),
        Ran::Passed(tests) if tests.is_empty() => None,
        Ran::Passed(tests) => {
            let parts: Vec<&str> = tests.iter().flat_map(|test| test.split("::")).collect();
            let not_ran: Vec<String> = names
                .iter()
                .filter(|name| !parts.contains(&name.as_str()))
                .cloned()
                .collect();
            if !names.is_empty() && not_ran.len() == names.len() {
                Some(Ran::Unknown(
                    "no test ran under the name of its module".to_owned(),
                ))
            } else if !not_ran.is_empty() && has_a_condition(source) {
                Some(Ran::Unknown(format!(
                    "no test program has {}",
                    not_ran.join(", ")
                )))
            } else {
                Some(Ran::Passed(tests))
            }
        }
    }
}

#[cfg(test)]
mod tests;
