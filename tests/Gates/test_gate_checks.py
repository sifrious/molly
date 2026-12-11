"""Tests for bin/molly-gate-checks and the Semgrep rules (MME-9630).

Run: python3 -m unittest discover -s tests/Gates -p 'test_*.py'

The codename in these tests is a made-up word. The real list never enters this repository.
"""
import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
SCRIPT = ROOT / 'bin' / 'molly-gate-checks'
FAKE = 'qzcodenamex'


def clean_env(**extra):
    env = {k: v for k, v in os.environ.items() if not k.startswith('GIT_') and k not in ('MOLLY_SCRUB_MAP', 'MOLLY_FINAL_SLICE')}
    env.update(extra)
    return env


def run(args, cwd=ROOT, **env):
    return subprocess.run([str(SCRIPT), *args], capture_output=True, text=True, cwd=cwd, env=clean_env(**env))


class Workdir(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix='molly-gates-'))
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.list = self.tmp / 'scrub.json'
        self.list.write_text(json.dumps({FAKE: 'Public Name'}))

    def message(self, text):
        path = self.tmp / 'msg'
        path.write_text(text)
        return str(path)

    def repo(self):
        repo = self.tmp / 'repo'
        repo.mkdir()
        self.git(repo, 'init', '-q', '-b', 'main')
        self.git(repo, 'config', 'user.name', 'Test')
        self.git(repo, 'config', 'user.email', 'test@example.com')
        (repo / 'README.md').write_text('base\n')
        self.git(repo, 'add', '.')
        self.git(repo, 'commit', '-q', '-m', 'Base')
        self.git(repo, 'checkout', '-q', '-b', 'topic')
        return repo

    def git(self, repo, *args):
        subprocess.run(['git', *args], cwd=repo, check=True, capture_output=True, env=clean_env())

    def commit(self, repo, files, message='Change'):
        for name, text in files.items():
            path = repo / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        self.git(repo, 'add', '.')
        self.git(repo, 'commit', '-q', '-m', message)


class RefsTest(Workdir):
    def test_refs_passes(self):
        result = run(['refs', '--message-file', self.message('Port the probe\n\nRefs MME-9510\n')])
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_closes_fails_and_names_rule_and_source(self):
        result = run(['refs', '--message-file', self.message('Port the probe\n\nCloses MME-9510\n')])
        self.assertEqual(result.returncode, 1)
        self.assertIn('[molly-closes-instead-of-refs]', result.stdout)
        self.assertIn(':3:', result.stdout)
        self.assertIn('pull/214#issuecomment-7541214984', result.stdout)

    def test_other_verbs_and_forms_fail(self):
        for text in ('fixes MME-1', 'Resolved: MME-22', 'CLOSE MME-3', 'closes https://linear.app/sifirous/issue/MME-4/x'):
            result = run(['refs', '--message-file', self.message(f'Subject\n\n{text}\n')])
            self.assertEqual(result.returncode, 1, text)

    def test_issue_number_references_fail(self):
        for text in ('fixes #1', 'Closes #123', 'Resolved: #7', 'closes sifrious/molly#12', 'Fixed #9', 'fixes GH-4', 'Closes: gh-12', 'resolved GH-7'):
            result = run(['refs', '--message-file', self.message(f'Subject\n\n{text}\n')])
            self.assertEqual(result.returncode, 1, text)
            self.assertIn('[molly-closes-instead-of-refs]', result.stdout)

    def test_a_bare_closing_keyword_on_its_own_line_fails(self):
        for text in ('Closed', 'closed.', 'Fixes:', 'Resolves', '  Closes  '):
            result = run(['refs', '--message-file', self.message(f'Subject\n\n{text}\nRefs MME-1\n')])
            self.assertEqual(result.returncode, 1, repr(text))
            self.assertIn('on a line of its own', result.stdout)

    def test_ordinary_prose_with_those_words_passes(self):
        for text in ('Fixed the retry loop in the tracker', 'Fixed GH hooks that ran twice', 'The port closes GH-style links', 'The port closes the socket after a read', 'Resolve paths before comparing them'):
            result = run(['refs', '--message-file', self.message(f'{text}\n\nRefs MME-9630\n')])
            self.assertEqual(result.returncode, 0, text + result.stdout)

    def test_close_without_a_ticket_passes(self):
        result = run(['refs', '--message-file', self.message('Close the file handle after the read\n')])
        self.assertEqual(result.returncode, 0)

    def test_final_slice_allows_only_that_ticket(self):
        path = self.message('Finish it\n\nCloses MME-9510\nFixes MME-9511\n')
        result = run(['refs', '--message-file', path], MOLLY_FINAL_SLICE='MME-9510')
        self.assertEqual(result.returncode, 1)
        self.assertNotIn('MME-9510 when', result.stdout)
        self.assertIn('MME-9511', result.stdout)

    def test_range_checks_every_commit(self):
        repo = self.repo()
        self.commit(repo, {'a.txt': 'a'}, 'First\n\nRefs MME-1')
        self.commit(repo, {'b.txt': 'b'}, 'Second\n\nFixes MME-2')
        result = run(['refs', '--range', 'main..HEAD'], cwd=repo)
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stdout.count('[molly-closes-instead-of-refs]'), 1)

    def test_pr_body_file(self):
        body = self.message('Summary\n\nCloses MME-9\n')
        self.assertEqual(run(['refs', '--text-file', body]).returncode, 1)


class CodenameTest(Workdir):
    def test_case_variants_in_a_message_fail_and_the_word_is_not_printed(self):
        for variant in (FAKE, FAKE.upper(), 'QzCodeNameX'):
            result = run(['codename', '--message-file', self.message(f'Port it\n\nFrom {variant} notes\n')], MOLLY_SCRUB_MAP=str(self.list))
            self.assertEqual(result.returncode, 1, variant)
            self.assertIn('[molly-codename-leak]', result.stdout)
            self.assertIn('pull/188#issuecomment-7475225225', result.stdout)
            self.assertNotIn(FAKE, (result.stdout + result.stderr).lower())

    def test_clean_message_passes(self):
        result = run(['codename', '--message-file', self.message('Port the probe\n')], MOLLY_SCRUB_MAP=str(self.list))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_missing_list_fails_closed(self):
        result = run(['codename', '--message-file', self.message('Port the probe\n')], MOLLY_SCRUB_MAP=str(self.tmp / 'absent.json'))
        self.assertEqual(result.returncode, 2)
        self.assertIn('does not pass without a list', result.stderr)

    def test_empty_list_is_an_explicit_choice_and_passes(self):
        empty = self.tmp / 'empty.json'
        empty.write_text('{}')
        result = run(['codename', '--message-file', self.message('anything\n')], MOLLY_SCRUB_MAP=str(empty))
        self.assertEqual(result.returncode, 0)

    def test_range_finds_added_lines_file_names_and_commit_messages(self):
        repo = self.repo()
        self.commit(repo, {'docs/notes.md': f'ok\nsee {FAKE.title()} for details\n'}, 'Add notes')
        result = run(['codename', '--range', 'main..HEAD'], cwd=repo, MOLLY_SCRUB_MAP=str(self.list))
        self.assertEqual(result.returncode, 1)
        self.assertIn('docs/notes.md:2:', result.stdout)
        repo2 = self.tmp / 'repo'
        self.commit(repo2, {f'{FAKE.upper()}.txt': 'x'}, f'Mention {FAKE.upper()}')
        result = run(['codename', '--range', 'main..HEAD'], cwd=repo2, MOLLY_SCRUB_MAP=str(self.list))
        self.assertIn('file name', result.stdout)
        self.assertIn('commit message', result.stdout)

    def test_range_without_leak_passes(self):
        repo = self.repo()
        self.commit(repo, {'a.txt': 'plain\n'}, 'Plain change')
        result = run(['codename', '--range', 'main..HEAD'], cwd=repo, MOLLY_SCRUB_MAP=str(self.list))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)


class NoLeakTest(Workdir):
    """The word list must never reach stdout or stderr, in a name, a message or a line, run
    directly or through the lefthook job. A path that holds a codename is withheld."""

    def setUp(self):
        super().setUp()
        self.repo_dir = self.repo()
        self.git(self.repo_dir, 'update-ref', 'refs/remotes/origin/main', 'main')
        (self.repo_dir / 'bin').mkdir()
        shutil.copy(SCRIPT, self.repo_dir / 'bin' / 'molly-gate-checks')
        shutil.copy(ROOT / 'lefthook.yml', self.repo_dir / 'lefthook.yml')

    def outputs(self):
        """Both ways of running the codename check, as (label, completed process)."""
        env = {'MOLLY_SCRUB_MAP': str(self.list)}
        direct = subprocess.run(['python3', 'bin/molly-gate-checks', 'codename', '--range', 'origin/main..HEAD'], capture_output=True, text=True, cwd=self.repo_dir, env=clean_env(**env))
        lefthook = shutil.which('lefthook')
        self.assertIsNotNone(lefthook, 'lefthook is not on PATH. brew install lefthook')
        job = subprocess.run([lefthook, 'run', 'pre-push', '--force', '--no-auto-install', '--job', 'private codenames'], capture_output=True, text=True, cwd=self.repo_dir, env=clean_env(**env))
        return [('direct', direct), ('lefthook job', job)]

    def assert_no_word(self, expect_withheld=False):
        for label, result in self.outputs():
            text = result.stdout + result.stderr
            self.assertNotEqual(result.returncode, 0, f'{label}: the leak was not refused: {text}')
            self.assertNotIn(FAKE, text.lower(), f'{label} printed the word')
            self.assertIn('molly-codename-leak', text, label)
            if expect_withheld:
                self.assertIn('path withheld', text, label)

    def test_a_file_name_with_the_word_is_withheld(self):
        self.commit(self.repo_dir, {f'{FAKE.title()}Canary-file.txt': 'plain content\n'}, 'Add a file')
        self.assert_no_word(expect_withheld=True)

    def test_a_nested_path_with_the_word_is_withheld(self):
        self.commit(self.repo_dir, {f'docs/{FAKE.upper()}/notes.md': 'plain\n'}, 'Add notes')
        self.assert_no_word(expect_withheld=True)

    def test_file_content_with_the_word_is_not_echoed(self):
        self.commit(self.repo_dir, {'notes.txt': f'see {FAKE.title()} for details\n'}, 'Add notes')
        self.assert_no_word()
        for label, result in self.outputs():
            self.assertIn('notes.txt:1:', result.stdout + result.stderr, label)

    def test_name_and_content_together(self):
        self.commit(self.repo_dir, {f'{FAKE}-file.txt': f'{FAKE.upper()} inside\n'}, 'Add a file')
        self.assert_no_word(expect_withheld=True)

    def test_a_commit_message_with_the_word_is_not_echoed(self):
        self.commit(self.repo_dir, {'a.txt': 'x\n'}, f'Port {FAKE.title()} notes')
        self.assert_no_word()

    def test_the_test_presence_report_withholds_a_production_path_with_the_word(self):
        self.commit(self.repo_dir, {f'crates/molly-core/src/{FAKE.title()}.rs': 'pub fn a() {}\n'}, 'Add a module')
        result = subprocess.run(['python3', 'bin/molly-gate-checks', 'tests', '--range', 'origin/main..HEAD'], capture_output=True, text=True, cwd=self.repo_dir, env=clean_env(MOLLY_SCRUB_MAP=str(self.list)))
        text = result.stdout + result.stderr
        self.assertIn('REVIEW REQUIRED', text)
        self.assertNotIn(FAKE, text.lower())
        self.assertIn('path withheld', text)


class TestPresenceTest(Workdir):
    def test_production_change_without_test_requires_review_but_exits_zero(self):
        repo = self.repo()
        self.commit(repo, {'crates/molly-core/src/lib.rs': 'pub fn a() {}\n'})
        result = run(['tests', '--range', 'main..HEAD'], cwd=repo)
        self.assertEqual(result.returncode, 0)
        self.assertIn('REVIEW REQUIRED', result.stdout)
        self.assertIn('crates/molly-core/src/lib.rs:1:', result.stdout)

    def test_php_production_change_without_test(self):
        repo = self.repo()
        self.commit(repo, {'src/Thing.php': '<?php\n'})
        self.assertIn('REVIEW REQUIRED', run(['tests', '--range', 'main..HEAD'], cwd=repo).stdout)

    def test_change_with_a_test_file_does_not_require_review(self):
        repo = self.repo()
        self.commit(repo, {'crates/molly-core/src/lib.rs': 'pub fn a() {}\n', 'crates/molly-core/tests/a.rs': '#[test] fn t() {}\n'})
        result = run(['tests', '--range', 'main..HEAD'], cwd=repo)
        self.assertNotIn('REVIEW REQUIRED', result.stdout)
        self.assertIn('does not show the tests cover edges', result.stdout)

    def test_inline_rust_test_module_counts(self):
        repo = self.repo()
        self.commit(repo, {'crates/molly-core/src/lib.rs': 'pub fn a() {}\n#[cfg(test)]\nmod tests {}\n'})
        self.assertNotIn('REVIEW REQUIRED', run(['tests', '--range', 'main..HEAD'], cwd=repo).stdout)

    def test_no_production_change_still_prints_a_line(self):
        repo = self.repo()
        self.commit(repo, {'docs/a.md': 'x\n'})
        result = run(['tests', '--range', 'main..HEAD'], cwd=repo)
        self.assertEqual(result.returncode, 0)
        self.assertIn('Nothing to review', result.stdout)


class SemgrepTest(unittest.TestCase):
    def test_fixtures_are_caught_by_the_local_rules(self):
        semgrep = shutil.which('semgrep')
        self.assertIsNotNone(semgrep, 'semgrep is not on PATH. brew install semgrep')
        env = clean_env(SEMGREP_SEND_METRICS='off')
        for fixture in ('quadratic-search-rust.rs', 'quadratic-search-php.php'):
            result = subprocess.run(
                [semgrep, 'scan', '--config', str(ROOT / '.semgrep'), '--metrics=off', '--disable-version-check', '--error', '--quiet', str(ROOT / '.semgrep' / fixture)],
                capture_output=True, text=True, env=env, cwd=ROOT,
            )
            self.assertEqual(result.returncode, 1, f'{fixture}: {result.stdout}{result.stderr}')
            self.assertIn('molly-quadratic-search-in-loop', result.stdout)


if __name__ == '__main__':
    unittest.main()
