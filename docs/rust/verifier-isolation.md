# What `isolation: limited` means

> For maintainers. Applies to `molly-core verify` (MME-9523) and the loop that calls it (MME-9517). The open work for real OS isolation is MME-7375.

Every verdict says `isolation: limited`. On every OS, the verifier runs the task's commands (for example `cargo test --offline` or `vendor/bin/pest tests/Unit`) without an OS sandbox. A `PASS` means the checks below held and the protected tests ran and passed. It does not mean that the candidate code was contained.

## What the verifier enforces

Nothing runs until all of these hold:

1. The diff is not empty, and its base equals the frozen base.
2. The patch text has no symlink, gitlink, directory or unreadable mode line. Modes are parsed as octal, so `0120000` counts as a symlink. Binary patches are refused.
3. `git apply --numstat -z` reports only authorized paths. "Authorized" excludes path escapes, protected paths and build-control files: `build.rs`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain*`, `rustfmt.toml`, `clippy.toml` (also with a dot in front), anything under `.cargo/` or `.git*`, `.gitattributes`, `.gitmodules`, and other manifests. For PHP these are `composer.json`, `composer.lock`, `phpunit.xml` (also with `.dist`), `pint.json`, `tests/Pest.php` and everything in the `vendor/` at the root. Build-control files are refused even when the task authorizes them. This reads git's view of the patch, so headerless or mixed-format sections are covered. No path comes from the text of the patch, which can name another file than the one that Git changes, and a file name can hold any characters. For a file that moves, Git names only the new place here. Item 4 sees the old one.
4. After applying, `git diff --cached --raw --no-renames -z` reports only authorized paths, each with mode 100644 or 100755. A walk of the whole tree finds no symlink and no other non-regular file, and no file that is neither in the base nor authorized. Ignored paths are included. A link that the base already has gives `NOT_RUN` with `symlink_in_base`, because the patch did not make it. The verifier does not work in a repository with links.
5. Every protected file is byte-identical to the base.

`FAIL` is about the candidate. An error of Git is not, so it gives `NOT_RUN`, and the blocker begins with the name of the step, for example `workspace_unavailable`, `git_apply` or `git_add`. This happens when Git is not there, when a signal ends it, when one command takes longer than 300 seconds, and when it cannot write a file. The verdict is `FAIL` with `does_not_apply` only when Git reads the patch and says no to it.

While commands run:

* The environment is cleared. Only `PATH`, `HOME`, `USER`, `LOGNAME`, `LANG`, `LC_ALL`, `TMPDIR`, `CARGO_HOME`, `RUSTUP_HOME` and `RUSTUP_TOOLCHAIN` pass through, plus `CARGO_TARGET_DIR` (a scratch directory), `CARGO_TERM_COLOR=never` and `CARGO_NET_OFFLINE=true`. A program from `vendor/bin/` gets an empty directory as its `HOME`.
* The Git commands of the verifier itself get the environment without the variables that begin with `GIT_`, so a verification in a Git hook does not reach the repository of the hook. They read no settings from outside the repository and run no hook ([what stays](../operating/molly-first.md#what-holds-for-both)). They ignore replacements made with `git replace`, so the base is the commit that you name and not another one in its place.
* The verifier works in a repository of its own, in its scratch directory. `git fetch` copies the frozen commit there, without its history, and computes the name of every object from its bytes. So a setting in the `.git/config` of the given repository starts no program and changes no verdict, and nothing is written there. A `.git/config` that Git cannot read gives `NOT_RUN` with `workspace_unavailable`, and so does an object that is missing or that has other bytes than its name says. In a partial clone, Git could ask the remote for a missing object, and the remote can be a program. Git 2.54 does not do that here. An older version may, and nobody has tried one. The verifier needs Git 2.29 or later. An older version does not know the options, so it gives `NOT_RUN` with `workspace_unavailable` and Git's `unknown option`, whatever the candidate is.
* A file that the base keeps in Git LFS is the pointer in the workspace, and not its content. A command that reads the content fails, and then the verdict is `FAIL` also for a right candidate. A run has the same limit when you give it a directory with pointers, so run `git lfs pull` before you copy it.
* `molly-core verify` on a repository that another user owns gives `NOT_RUN`, with `workspace_unavailable` and Git's own message about dubious ownership. That message suggests a `safe.directory` setting. It has no effect here, because the verifier does not read your settings. Verify a copy that belongs to you.
* Each command runs in its own process group. On timeout, and again after every command, the whole group is killed. If output pipes are still open 3 s after that, the result is `FAIL` with `process_escaped_group`.
* The verifier looks at the protected files again after each command, and after `cargo test --no-run`. A command that changed one gives `FAIL` with `protected_changed` and the command, and when compiling changed one, the test programs do not run.
* A `cargo test` command passes when it exits 0 and every file that [has to run](#which-tests-have-to-run) was run as a whole by a test program ([tests with Cargo](#tests-with-cargo)).
* A `vendor/bin/pest` or `vendor/bin/phpunit` command passes when its report has every test that has to run as passed ([tests with Pest and PHPUnit](#tests-with-pest-and-phpunit)).
* Any other test command that exits 0 gets `REVIEW_REQUIRED`, because nobody can read what became of each test.
* A [gate](#gates) passes when it exits 0.
* The whole output of a command goes through `molly-redaction`, using every secret-named variable in the verifier's environment. Local paths are then replaced: the workspace, the scratch directory, the temp directory and the home directory. Only then is the output cut to its last 4,000 bytes for `stdout_tail` and `stderr_tail`, so half of a secret cannot stay behind. `stdout_sha256` and `stderr_sha256` are the digests of what the command printed.

The model endpoint must be `http://` on a loopback address. Redirects are not followed. The message about a refused endpoint names the flag, `--ollama`, and not the URL, because a URL can hold a password.

## Which tests have to run

The tests come from the files at the frozen base, and never from the candidate. A task says which files these are:

* With `required_tests`: every `.rs` and `.php` file that one of its entries selects.
* Without it: every `.rs` and `.php` file that an entry of `protected` selects.

Every test command has to confirm all of these tests in its language. Two commands with one half each end in `FAIL`.

| The task and the base | Verdict |
| --- | --- |
| An entry of `required_tests` names a file that the base does not have, or a directory without a `.rs` or `.php` file. | `NOT_RUN` with `required_test_missing` |
| `protected` names a test file that the base does not have. | `NOT_RUN` with `required_test_missing` |
| No entry of `protected` covers an entry of `required_tests`. | `NOT_RUN` with `required_test_not_protected` |
| `"required_tests": []` | At most `REVIEW_REQUIRED`, with `no_protected_tests_identified`. An empty list requires no test, and that is not the same as no list |
| The commands passed, and none of them runs the tests of a language that a required test file has. | `REVIEW_REQUIRED` with `required_tests_not_run` |
| The commands passed, and an entry of `required_tests` selects only files in which no test ran. | `REVIEW_REQUIRED` with `required_tests_not_run` |

`molly-core run` asks the first three before the model is asked, and refuses the third one when it reads the task.

Without `required_tests`, a missing file and a language that no command runs matter only for a test file: a `.rs` or `.php` file that is below a `tests/` directory or named `tests.rs`. A `Cargo.lock` that does not exist can be protected, so that nobody adds one. The path decides this, and not the text. So a helper such as `tests/TestCase.php` counts as a test file. With a PHP command in the task it does no harm. With `"protected": ["tests/**"]` and only `cargo test`, the verdict is `REVIEW_REQUIRED`:

```text
required_tests_not_run: tests/TestCase.php (no command runs the PHP tests)
```

Name the Rust tests in `required_tests` then, for example `["tests/arith.rs"]`.

A `PASS` names what it confirmed, in the check `commands`:

```json
{"commands": 1, "files": ["src/ops/tests.rs", "tests/arith.rs"], "protected_tests_confirmed": ["add_returns_the_sum", "ops::tests::adds"]}
```

`files` has every `.rs` file with a test that ran, and every `.php` file in which the program found a test. A Rust test in the list has its name with its module, as `cargo test` prints it, and a PHP class its name and the number of its tests.

Without `required_tests`, nobody says that a protected `.rs` file has no test. Compare `files` with what you expect.

## Tests with Cargo

A protected file cannot change. So a test program that has the file in it, that came to its end, and that left none of its tests out, ran every test of the file. It does not matter how the tests are written: `#[test]`, `#[tokio::test]` or a macro. The verifier finds out which source files are in which program before any code of the candidate runs:

1. Before the first command it asks `cargo metadata --no-deps --offline`. The answer says where the workspace of Cargo is, and which packages have code that runs while Cargo compiles.
2. It runs the command with `--no-run`. Cargo compiles and names the test programs, and the compiler writes a list of source files beside each one. When the code does not compile, this output is the output of the command.
3. It runs the command as it is. Each program prints how many tests it runs, the result of each one, and how many were left out.

The verdict shows one command. Both runs have the same environment, and they share its `timeout_s`.

A test belongs to a file when its name begins with the module of the file: `ops::tests::adds` is in `src/ops/tests.rs` or `src/ops/tests/mod.rs`. Tests with the same name in two files are two tests.

For each file that has to run, the first line of this table that is true decides. A file can be in more than one program, such as `tests/common/mod.rs`. Then one program that ran all of it is enough, as long as none of its tests was ignored.

| What happened to the file | Verdict |
| --- | --- |
| One of its tests has `#[ignore]`, or its program ended without its last line, for example because the candidate called `std::process::exit(0)`. | `FAIL` with `tests_not_confirmed` |
| No test program has the file in it, and its text has a test. | `FAIL` with `tests_not_confirmed` |
| The command chose only some tests of the program, and nobody can say that it chose all tests of the file. | `REVIEW_REQUIRED` with `tests_unknown` |
| Its text has a test, and no test ran under the name of its module, or one is missing and the file has a `#[cfg(…)]`. | `REVIEW_REQUIRED` with `tests_unknown` |
| Its tests ran and passed. | The file is confirmed |
| It has no test, like a helper. | It does not matter, unless an entry of `required_tests` selects it |

When nobody knows which tests ran, the verdict is `REVIEW_REQUIRED` with `tests_unknown`, and the blocker has the reason. This happens when a list is missing or cannot be read, with `cargo test --doc`, and with a program that has `harness = false`. It also happens when the task authorizes code that runs while Cargo compiles, because this code could write another list. That is a build script with another name than `build.rs`, and every file in the package of a procedural macro or in a package that such a macro or a build script uses.

Keep these points in mind when you write a task:

* To run the tests of one file, choose its program or its module: `cargo test --test arith`, or `cargo test --lib ops::tests::`. A word that is in the path of the module chooses every test of the file. The name of one test does not.
* After `--` the verifier understands words that choose tests, and the options `--nocapture`, `--no-capture`, `--show-output` and `--test-threads`. With any other option, such as `--skip` or `--exact`, nobody can say which tests were left out.
* A test that is ignored in the frozen base makes every candidate fail. Leave such a file out of `required_tests`.
* Write each short option of Cargo as a word of its own. With `-rm below/Cargo.toml` nobody knows the workspace, and the verdict is `REVIEW_REQUIRED`. `-r -m below/Cargo.toml` is fine.
* A module with another name than its file needs a review: `#[path = "deep/other.rs"] mod name;`. Give both the same name.
* The verifier also looks at the text of a file for signs of a test. This can only take a `PASS` away and never give one. The signs are an attribute with the word `test` before a function, and, in a file that has to run, a line that begins with the call of a macro. A test that has neither sign is missed when its file is in no test program. An entry in `required_tests` finds it.

## Tests with Pest and PHPUnit

Give the program and the paths of the tests, and nothing else:

```json
{"cmd": ["vendor/bin/pest", "tests/Unit"], "timeout_s": 300}
```

The paths are inside the repository. With an option, or with another way to start the program (`php vendor/bin/pest`, `composer test`, `php artisan test`), a run that exits 0 gets `REVIEW_REQUIRED` with `test_run_unconfirmed`. An option can change which tests run and what the report says.

The verifier prepares such a task before anything of the candidate runs:

1. It copies the `vendor/` of the repository into the workspace. Links, `.env` files and `.git` entries stay out, and the check `vendor` in the verdict names each one. A repository without a `vendor/` ends in `NOT_RUN` with `vendor_unavailable`. Run `composer install` there.
2. It checks out the frozen base a second time, in a directory that the candidate never touches. There it asks the program for the tests in the `.php` files that [have to run](#which-tests-have-to-run), with `--list-tests-xml`. The check `protected_tests` has the answer: the number of tests in each class. Each row of a dataset counts as a test.

For this question the program starts as its first line says, with `/usr/bin/env php`, and with one setting more: `auto_prepend_file` is a script in the scratch directory of the verifier. When the program ends, the script writes down which test classes the program has loaded. So a file that the `php.ini` of this machine loads first is not loaded here, and a `vendor/bin/pest` with another first line ends in `NOT_RUN` with `tests_not_listed`. The commands of the task start as you wrote them.

Then it runs the commands of the task with `--log-junit`, and compares the report with these numbers. The first line of this table that is true decides:

| Result of a command | Verdict |
| --- | --- |
| It exits with anything but 0, runs out of time or leaves a process behind. | `FAIL`, as for every command. When the report says which tests failed, the blocker names them |
| The report is missing, empty or cut off, or has an element that the verifier does not know. | `FAIL` with `report_unreadable` |
| A class of these files has no test in the report. | `FAIL` with `test_classes_missing` |
| Such a class has fewer tests than in the frozen base. | `FAIL` with `tests_missing` |
| A test of such a class failed, had an error, or was skipped. | `FAIL` with `tests_not_passed`, and the names of the tests |
| The output says that a test failed, and the report does not. | `FAIL` with `output_says_failed` |
| Such a class has more tests than in the frozen base. | `REVIEW_REQUIRED` with `more_tests_than_listed` |
| None of these. | The command is confirmed |

A blocker names ten tests at most, and says how many more there are.

A program runs one test class of a file and does not mention a second one, so a confirmed command can still leave tests out. When every command passed, the verifier compares the test classes that the program has loaded with those in its list:

| What the program has loaded | Verdict |
| --- | --- |
| A test class in one of these files that is not in the list. | `REVIEW_REQUIRED` with `required_tests_not_run`, and the name and the file of the class |
| Nobody knows, because the answer is missing or cannot be read, or does not say which file a class in the list is in. | `REVIEW_REQUIRED` with `test_classes_unknown` |

```text
required_tests_not_run: Tests\Unit\MoreTest in tests/Unit/TwoTest.php (vendor/bin/pest runs only one test class of a file)
```

This needs PHPUnit 12.5 or later, or Pest 4 or later. An older version does not know the options for the list. The task then ends in `NOT_RUN` with `tests_not_listed`, and the blocker has the end of what the program printed.

Keep these points in mind when you choose the tests that have to run:

* Choose files that have tests. Pest also takes a helper, a `tests/TestCase.php` or a file with datasets, and finds no test in it. An entry of `required_tests` in which no file has a test ends in `REVIEW_REQUIRED`. PHPUnit stops at a file without a test class, and the task ends in `NOT_RUN`. With PHPUnit, protect such a file and name the others in `required_tests`.
* The program loads every one of these files to find its tests. So do not choose PHP files that do something when they are loaded, such as scripts in `tests/Fixtures`. Protect them, and leave them out of `required_tests`.
* When a task authorizes a file in `tests/`, protect every other file that the tests use: `tests/TestCase.php`, helpers and shared datasets.
* Put one test class into a file. From a file with two, the program runs one and does not mention the other. The verifier names the class that is left out, and the task ends in `REVIEW_REQUIRED`. Helpers, abstract classes, traits and enums can stay next to a test class. Which class runs:
  * PHPUnit takes the first class whose name ends with the name of the file. From an `EndTest.php` with `FrontEndTest` and then `EndTest` it runs `FrontEndTest`.
  * Pest takes the last class below `TestCase`, also when that one has no test. When the file has a test with `it()` or `test()`, it runs no class at all.
* The verifier asks the program which test classes it has loaded. It does not see these cases:
  * Two files that get the same class from Pest, which drops characters such as `-` from the name of a file. Of `a-bTest.php` and `abTest.php` only the first one runs. An entry of `required_tests` that names the second file ends in `REVIEW_REQUIRED`.
  * A file without a test that a pattern selects together with others, or that only `protected` selects. It is not in `files` of the verdict.
  * An abstract class with tests, when no class below it runs.
  * A class that PHP never declares, for example in an `if` that is not true.
* Two PHP commands with one half of the tests each end in `FAIL` with `test_classes_missing`. Give all paths to one command.
* A test that is skipped or marked as `todo` never passes. When a file has one in the frozen base already, every candidate ends in `FAIL` with `tests_not_passed`. Leave such a file out of `required_tests`.
* A dataset that comes from the code under test is not protected. The verifier sees that the number of rows changed, and not that a row has other values. Write the rows into the test file.
* The program reports a class that is skipped as a whole in `setUpBeforeClass` with no test at all, so the verdict says `test_classes_missing`.

And these when you install the packages:

* Without a `revision` in the task, `molly-core run` refuses a directory with a `.git` in it, and a package that Composer installed from source has one. Install with `composer install --prefer-dist`. With a `revision` the `.git` stays out of the copy.
* Composer links a package from a `path` repository into `vendor/`, and a link is not copied. Install with `COMPOSER_MIRROR_PATH_REPOS=1`, so that Composer copies it.
* Pest reads its plugins from `vendor/pest-plugins.json`. Composer writes this file when `pestphp/pest-plugin` is in `allow-plugins` of `composer.json`. Without it Pest does not know `--ci`, and the task ends in `NOT_RUN`.

## Gates

A gate is a command that only has to exit 0, such as `cargo fmt --check`. Give its entry in the task `"kind": "gate"`. An entry without a `kind` is a test command.

```json
"verification": [
  {"cmd": ["cargo", "fmt", "--all", "--check"], "timeout_s": 60, "kind": "gate"},
  {"cmd": ["cargo", "clippy", "--offline", "--workspace", "--all-targets", "--", "-D", "warnings"], "timeout_s": 900, "kind": "gate"},
  {"cmd": ["cargo", "test", "--offline"], "timeout_s": 900}
]
```

A gate never gives a `PASS`. It can only take one away.

| Commands of the task | Verdict |
| --- | --- |
| Every test command is confirmed and every gate exits 0. | `PASS` |
| A gate exits with anything but 0, runs out of time or leaves a process behind. | `FAIL`, with the end of its output in the verdict, like every command |
| All of them are gates, and all exit 0. | `REVIEW_REQUIRED` with `no_test_command` |
| A gate is not in the table below. | `NOT_RUN` with `gate_refused`. Nothing runs. `molly-core run` refuses such a task when it reads it, before it asks the model. |

The verifier accepts these gates, and these options:

| Gate | Options | After `--` |
| --- | --- | --- |
| `cargo fmt`, always with `--check` | `--all`, `--check`, `-p` or `--package` with a name | nothing, or exactly `--check` |
| `vendor/bin/pint`, always with `--test` | `--test`, and paths inside the repository | nothing |
| `cargo clippy` | `--workspace`, `--all-targets`, `--all-features`, `--no-default-features`, `--features` with a list, `--no-deps`, `--offline`, `--locked`, `-p` or `--package` with a name, `-j` with a number | nothing, or exactly `-D warnings` |

Write each word of the command as its own text, so `"-D", "warnings"` and not `"-D warnings"`. The lists are in `crates/molly-verify/src/runner.rs`. Any other option refuses the task, also one that would do no harm, because some look like a check and are none:

* `cargo fmt` without `--check`, `cargo fmt --check -- -- --check`, `cargo clippy --fix` and `vendor/bin/pint` without `--test` write files. The tests after them would run on code that is not the candidate.
* `--version`, `--help`, and `--bins` in a crate without a binary exit 0 and check nothing.
* `-D` with the name of any other lint is refused, because clippy only warns about a name it does not know. With a typo such as `-D warning` it exits 0 and denies nothing. Deny single lints in `Cargo.toml`, under `[lints]`.
* `vendor/bin/pint --preset empty` passes every code, and so does `--config` with a file that names this preset. Pint takes its rules from the `pint.json` of the frozen base.
* `--config` sets an option of Cargo or rustfmt from the task. `disable_all_formatting=true` makes every code pass. Put settings into the repository. The verifier takes them from the frozen base, and a candidate cannot change them. For the same reason `-A`, `-W` and `--cap-lints` are not accepted. Allow a lint in `Cargo.toml` too.
* `cargo +nightly` picks a toolchain. The gates use the toolchain that the tests use: the one in `rust-toolchain.toml`, which a candidate cannot change, or the one in `RUSTUP_TOOLCHAIN`.

Keep these limits in mind:

* A candidate can write `#![allow(clippy::all)]`, `#[rustfmt::skip]` or, for Pint, `// @php-cs-fixer-ignore array_syntax` into its own file, and then the gate exits 0. Look for them when you read the diff.
* Without `-D warnings`, `cargo clippy` exits 0 when it has warnings, unless the repository denies them. Without `--workspace` it looks at the package in the root only, and with `-p` and the name of a dependency at none of your files.
* `vendor/bin/pint --test` exits 0 for a directory without PHP files and for a file that is no PHP. Name the PHP files that the task changes.
* A gate sees the files as the commands before it left them, and a test can write files. Put the gates first.
* rustfmt reads the settings in your home directory when the repository has none.
* A gate whose tool is not installed gives `FAIL`, because `cargo` itself runs and exits with an error. The output in the verdict names the missing command.

## What it does not stop

The commands run as the invoking user. Code in an authorized file is compiled and run by the tests. Until MME-7375, that code can do the following:

* Read and write any file the user can. That includes `~/.ssh`, keychains, other repositories and the evidence directory, before or after the verdict is written. Verdicts and evidence are only as trustworthy as the account that holds them.
* Use the network. `CARGO_NET_OFFLINE` only stops cargo itself.
* Start processes that leave the process group, for example with `setsid` or a double fork, and outlive the timeout. The pipe check catches the ones that keep output open, but not ones that close it.
* Forge the output of its own test program, by writing the line `test … ok` for each protected test and the last line with the right numbers, and exiting 0. The verifier notices a plain `exit(0)`, other numbers, and the output of a program that does not exist. A line about a program in a warning of the compiler, for example with `#[deprecated(note = "…")]`, gives `REVIEW_REQUIRED`, also when the candidate brings a list of source files for it. The verifier cannot notice code that imitates its own program exactly.
* Change a protected file and put it back before the next look, from a process of a build script or within one test (MME-9798). Unprotected files, new files and `target/` are not looked at.
* Change the programs and the lists of the next `cargo test`. The list of a command is read before its programs run, but the programs of an earlier command can already write into the target directory.
* Forge the report of Pest or PHPUnit in the same way. The path of the report is in the arguments of the process, and the code under test can write to it and then replace the process with `pcntl_exec`.
* Change how Pest and PHPUnit judge a test. The code under test runs in their process, so it can define a class of PHPUnit before PHPUnit loads its own, and then every assertion passes. Look for `eval`, and for a namespace that is not one of the project, when you read the diff.
* Change the files in the workspace while a command runs, also `vendor/` and the tests. The list of the protected tests is safe from this, because it is made before. The commands after it see the changed files.
* Read secrets that live outside the environment, in files the user can read, and print them. Redaction only knows environment values. `molly-core run` leaves the `.env` files out of its copy of the repository, but a command can still read the original by its path.

Two ways to a wrong `PASS` need no running code, so a sandbox does not stop them. Look for them when you read the diff:

* A macro in an authorized file makes the tests in a protected one, and the candidate changes it so that it makes fewer. The compiler knows only the tests that are left.
* The candidate takes a protected file out of its module and reads it as a text, with `include_str!`. The compiler still names the file among the sources. When the candidate also writes a test with the module and the name of a protected one, the file looks as if it ran.

One more way to a wrong `PASS` does not need the candidate. `vendor/` is not part of the frozen commit, so the verifier takes it from the repository that you give it, and its code runs with the tests. The verifier does not compare it with `composer.lock`. `molly-core run` does that before, for a task with a `revision`: it compares [the names, versions and references](../operating/molly-first.md#the-packages-of-a-php-project), but not the files. Give the verifier a repository whose `vendor/` comes from your own `composer install`.

Linux gets the same treatment. No seccomp, namespace or container isolation is applied there either. Any Linux-specific security property stays unverified until it is run in an authorized Linux environment.

## Until there is a sandbox

Treat `PASS` as "the tests and scope checks held", not as "the code is safe to run". Run Molly only on repositories and tasks you would run `cargo test` on yourself, under an account that holds no credentials you are not willing to expose.
