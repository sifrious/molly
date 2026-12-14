"""Tests for bin/molly-gate-checks and the Semgrep rules (MME-9630, MME-9696).

Run: python3 -m unittest discover -s tests/Gates -p 'test_*.py'

The codename in these tests is a made-up word. The real list never enters this repository.
"""
import json
import os
import shutil
import signal
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
SCRIPT = ROOT / 'bin' / 'molly-gate-checks'
FAKE = 'qzcodenamex'


def clean_env(**extra):
    env = {k: v for k, v in os.environ.items() if not k.startswith('GIT_') and k not in ('MOLLY_SCRUB_MAP', 'MOLLY_FINAL_SLICE')}
    env.update(extra)
    return env


def run(args, cwd=ROOT, stdin=None, **env):
    return subprocess.run([str(SCRIPT), *args], capture_output=True, text=True, cwd=cwd, input=stdin, env=clean_env(**env))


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

    def install(self, repo, *more):
        """Copy the check and the list of the push jobs from this repository into another one."""
        for name in ('bin/molly-gate-checks', 'bin/molly_gate_reads.py', 'lefthook.yml', *more):
            (repo / name).parent.mkdir(exist_ok=True)
            shutil.copy(ROOT / name, repo / name)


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


class PushCase(Workdir):
    """Runs the check over main..HEAD. No test may see the word in what it prints."""

    def check(self, repo, *options, stdin=None):
        result = run(['codename', '--range', 'main..HEAD', *options], cwd=repo, stdin=stdin, MOLLY_SCRUB_MAP=str(self.list))
        self.assertNotIn(FAKE, (result.stdout + result.stderr).lower())
        return result

    def assert_found(self, repo, *places):
        return self.assert_places(self.check(repo), *places)

    def assert_places(self, result, *places):
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        found = [line.partition(': [molly-codename-leak] ')[0] for line in result.stdout.splitlines() if '[molly-codename-leak]' in line]
        self.assertEqual(found, list(places), result.stdout)
        return result

    def id_of(self, repo, name):
        return subprocess.run(['git', 'rev-parse', '--verify', name], cwd=repo, check=True, capture_output=True, text=True, env=clean_env()).stdout.strip()


class PushedFilesTest(PushCase):
    """A push publishes every version of every file in its commits, whatever a diff shows of it."""

    def test_a_file_is_read_whatever_its_name_is(self):
        repo = self.repo()
        # On a Mac, Git would store a letter that is two characters as one.
        self.git(repo, 'config', 'core.precomposeunicode', 'false')
        for name in ('plain.md', 'a b.md', 'gr\u00fcn.md', 'mu\u0308de.md', 'a"b.md', 'a\\b.md', 'a\tb.md', '+b.md'):
            with self.subTest(name=name):
                self.commit(repo, {name: f'one\n{FAKE}\n'})
                self.assert_found(repo, f'{name}:2')
                self.git(repo, 'reset', '-q', '--hard', 'main')

    def test_a_name_that_is_not_text_is_no_way_past_the_check(self):
        repo = self.repo()
        self.commit(repo, {'a.md': f'{FAKE}\n'})
        blob = subprocess.run(['git', 'rev-parse', 'HEAD:a.md'], cwd=repo, capture_output=True, env=clean_env()).stdout.strip()
        # A Mac has no such file, but Git can have its name.
        self.git(repo, 'update-index', '--add', '--cacheinfo', b'100644,' + blob + b',\xff.md')
        self.git(repo, 'commit', '-q', '-m', 'A name in an old encoding')
        self.assert_found(repo, 'a.md:1', '\ufffd.md:1')

    def test_every_line_is_read_whatever_stands_before_it(self):
        repo = self.repo()
        for before in ('++ b/other.md', '+++ b/other.md', '@@ -1 +900 @@', 'diff --git a/x b/x', 'one\ftwo', 'one\rtwo', 'one\u2028two', 'one\u0085two', 'one\0two'):
            with self.subTest(before=before):
                self.commit(repo, {'a.md': f'{before}\n{before} {FAKE}\nlast {FAKE.upper()}'})
                self.assert_found(repo, 'a.md:2', 'a.md:3')
                self.git(repo, 'reset', '-q', '--hard', 'main')

    def test_git_settings_and_attributes_hide_nothing(self):
        repo = self.repo()
        self.commit(repo, {'a.md': f'{FAKE}\n', '.gitattributes': '*.md -diff\n'})
        for setting in ('diff.noprefix', 'diff.mnemonicPrefix', 'diff.suppressBlankEmpty'):
            self.git(repo, 'config', setting, 'true')
            self.assert_found(repo, 'a.md:1')

    def test_a_replacement_in_this_clone_hides_nothing(self):
        repo = self.repo()
        self.commit(repo, {'a.md': f'{FAKE}\n'})
        self.commit(repo, {'a.md': 'plain\n'})
        self.git(repo, 'replace', 'HEAD~1:a.md', 'HEAD:a.md')
        self.assert_found(repo, 'a.md:1')

    def test_a_line_that_a_later_commit_removes_is_found_with_the_commit(self):
        repo = self.repo()
        self.commit(repo, {'a.md': f'one\n{FAKE}\n', 'b.md': 'plain\n'})
        leak = subprocess.run(['git', 'rev-parse', 'HEAD'], cwd=repo, capture_output=True, text=True, env=clean_env()).stdout
        self.commit(repo, {'a.md': 'one\n'})
        self.commit(repo, {'a.md': f'one\n{FAKE}\n'}, 'The same once more')
        result = self.assert_found(repo, 'a.md:2')
        self.assertIn(f'commit {leak[:12]} ', result.stdout)
        (repo / 'a.md').unlink()
        self.commit(repo, {})
        self.assert_found(repo, 'a.md:2')

    def test_a_merge_is_read_where_it_is_not_as_one_of_its_parents(self):
        repo = self.repo()
        self.commit(repo, {'a.md': 'ours\n'})
        self.git(repo, 'checkout', '-q', '-b', 'side', 'main')
        self.commit(repo, {'b.md': 'theirs\n'})
        self.git(repo, 'merge', '-q', '--no-commit', '--no-ff', 'topic')
        self.assertEqual(self.check(repo).returncode, 0)
        self.commit(repo, {'a.md': f'ours\n{FAKE}\n'}, 'Merge')
        self.assert_found(repo, 'a.md:2')

    def test_a_merge_brings_no_file_that_a_parent_has(self):
        repo = self.repo()
        self.commit(repo, {'new.md': 'plain\n'})
        self.git(repo, 'checkout', '-q', 'main')
        self.commit(repo, {'old.md': f'{FAKE}\n'})
        self.git(repo, 'checkout', '-q', 'topic')
        self.git(repo, 'merge', '-q', '--no-ff', '-m', 'Merge', 'main')
        self.assertEqual(self.check(repo).returncode, 0)

    def test_a_commit_without_a_parent_is_read(self):
        repo = self.repo()
        self.git(repo, 'checkout', '-q', '--orphan', 'again')
        self.commit(repo, {'README.md': f'{FAKE}\n'})
        self.assert_found(repo, 'README.md:1')

    def test_a_submodule_has_a_name_and_no_content(self):
        repo = self.repo()
        for name, code in (('library', 0), (FAKE, 1)):
            with self.subTest(code=code):
                self.git(repo, 'update-index', '--add', '--cacheinfo', f'160000,{"1" * 40},{name}')
                self.git(repo, 'commit', '-q', '-m', 'Add a submodule')
                result = self.check(repo)
                self.assertEqual(result.returncode, code, result.stdout + result.stderr)

    def test_a_moved_file_is_found_by_its_new_name_and_a_link_by_its_target(self):
        repo = self.repo()
        self.git(repo, 'mv', 'README.md', f'{FAKE}.md')
        os.symlink(f'../{FAKE}', repo / 'link')
        self.commit(repo, {})
        result = self.check(repo)
        self.assertEqual(result.returncode, 1)
        self.assertIn('file name', result.stdout)
        self.assertIn('link:1: ', result.stdout)

    def test_what_the_push_does_not_bring_is_not_read(self):
        repo = self.repo()
        self.git(repo, 'checkout', '-q', 'main')
        self.commit(repo, {'old.md': f'{FAKE}\n', f'{FAKE}.md': 'plain\n'}, f'Port {FAKE}')
        self.git(repo, 'checkout', '-q', '-B', 'topic')
        self.git(repo, 'rm', '-q', f'{FAKE}.md')
        self.commit(repo, {'new.md': 'plain\n'}, 'Remove a file')
        self.assertEqual(self.check(repo).returncode, 0)
        self.commit(repo, {'old.md': f'{FAKE}\nmore\n'}, 'Change a file')
        self.assert_found(repo, 'old.md:1')

    def test_the_check_fails_when_git_cannot_read_the_range(self):
        repo = self.repo()
        self.commit(repo, {'a.md': 'plain\n'})
        result = run(['codename', '--range', 'nowhere..HEAD'], cwd=repo, MOLLY_SCRUB_MAP=str(self.list))
        self.assertEqual(result.returncode, 2)
        blob = subprocess.run(['git', 'rev-parse', 'HEAD:a.md'], cwd=repo, capture_output=True, text=True, env=clean_env()).stdout.strip()
        (repo / '.git' / 'objects' / blob[:2] / blob[2:]).unlink()
        result = self.check(repo)
        self.assertEqual(result.returncode, 2, result.stdout)
        self.assertNotIn('none found', result.stdout)


class PushedCommitsTest(PushCase):
    """A push publishes every line of a commit, and not only the message."""

    WHO = 'Test <test@example.com> 1700000000 +0000'

    def add_commit(self, repo, *headers, message='Plain\n'):
        """Put a commit with these headers on the branch. It changes no file. Return its short id."""
        lines = [f"tree {self.id_of(repo, 'HEAD^{tree}')}", f"parent {self.id_of(repo, 'HEAD')}", *headers]
        text = '\n'.join(lines) + f'\n\n{message}'
        made = subprocess.run(['git', 'hash-object', '-t', 'commit', '-w', '--stdin'], cwd=repo, check=True, capture_output=True, text=True, input=text, env=clean_env())
        self.git(repo, 'reset', '-q', '--hard', made.stdout.strip())
        return made.stdout.strip()[:12]

    def test_every_header_is_read_and_named(self):
        repo = self.repo()
        author, committer = f'author {self.WHO}', f'committer {self.WHO}'
        signature = 'gpgsig -----BEGIN\n \n'
        for name, line, headers in (
            ('author', 1, [author.replace('Test', FAKE.title()), committer]),
            ('author', 1, [author.replace('example', FAKE), committer]),
            ('committer', 1, [author, committer.replace('Test', FAKE.upper())]),
            ('committer', 1, [author, committer.replace('example', FAKE)]),
            ('x-source', 1, [author, committer, f'x-source {FAKE}']),
            ('gpgsig', 4, [author, committer, f'{signature} one\n two {FAKE}\n -----END', 'x-source plain']),
        ):
            with self.subTest(headers=headers):
                commit = self.add_commit(repo, *headers)
                result = self.assert_found(repo, f'commit {commit}:{line}')
                self.assertIn(f'{name} of commit {commit} contains private codename #1 ', result.stdout)
                self.git(repo, 'reset', '-q', '--hard', 'main')

    def test_the_name_of_a_header_is_read_and_withheld(self):
        repo = self.repo()
        commit = self.add_commit(repo, f'author {self.WHO}', f'committer {self.WHO}', f'x-{FAKE} plain')
        self.assertIn('withheld', self.assert_found(repo, f'commit {commit}:1').stdout)

    def test_each_part_is_a_finding_and_the_message_keeps_its_lines(self):
        repo = self.repo()
        commit = self.add_commit(repo, f'author {FAKE} <test@example.com> 1700000000 +0000', f'committer {self.WHO}', message=f'Subject\n\nSee {FAKE}\n\nauthor {FAKE}\n')
        result = self.assert_found(repo, f'commit {commit}:1', f'commit {commit}:3', f'commit {commit}:5')
        self.assertEqual(result.stdout.count(f'author of commit {commit} contains '), 1)
        self.assertEqual(result.stdout.count('] commit message contains '), 2)

    def test_plain_headers_pass(self):
        repo = self.repo()
        self.add_commit(repo, f'author {self.WHO}', f'committer {self.WHO}', 'gpgsig -----BEGIN\n \n one\n -----END', message='')
        self.assertEqual(self.check(repo).returncode, 0)


class FailureTest(PushCase):
    """A check that cannot run says why, without a name of the list."""

    def assert_fails(self, result, *expected):
        self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
        self.assertNotIn(FAKE, (result.stdout + result.stderr).lower())
        self.assertNotIn('none found', result.stdout)
        for text in expected:
            self.assertIn(text, result.stderr)

    def test_a_name_in_a_failure_is_withheld_and_the_other_lines_stay(self):
        repo = self.repo()
        for command in ('codename', 'refs', 'tests', 'ui'):
            for value, expected in ((f'main..{FAKE.title()}', '\nUse '), (f'main-{FAKE}', 'withheld'), ('main..nowhere', 'nowhere')):
                with self.subTest(command=command, value=value):
                    result = run([command, '--range', value], cwd=repo, MOLLY_SCRUB_MAP=str(self.list))
                    self.assert_fails(result, expected)

    def test_a_list_that_cannot_be_read_fails_the_check_of_names_only(self):
        repo = self.repo()
        self.commit(repo, {'src/Thing.php': '<?php\n'})
        for text, reason in (('{', 'cannot read codename list'), ('1', 'must be a JSON object or array'), (None, 'codename list not found')):
            with self.subTest(text=text):
                self.list.unlink() if text is None else self.list.write_text(text)
                self.assert_fails(self.check(repo), reason, str(self.list))
                result = run(['tests', '--range', 'main..HEAD'], cwd=repo, MOLLY_SCRUB_MAP=str(self.list))
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn('src/Thing.php:1:', result.stdout)
                self.assert_fails(run(['tests', '--range', 'main..nowhere'], cwd=repo, MOLLY_SCRUB_MAP=str(self.list)), 'nowhere')


class PushedRefsTest(PushCase):
    """A push publishes what its refs lead to, whatever branch is checked out, and the names of the refs."""

    GONE = '0' * 40

    def setUp(self):
        super().setUp()
        self.repo_dir = self.repo()

    def push(self, *refs):
        """Check a push of (local ref, remote ref), with the lines that Git gives to the hook."""
        return self.check_lines(''.join(f'{local} {self.id_of(self.repo_dir, local)} {remote} {self.GONE}\n' for local, remote in refs))

    def check_lines(self, text):
        return self.check(self.repo_dir, '--pushed', stdin=text)

    def leave(self, files, message='Change'):
        """Commit on a new branch, and go back to one that has none of it."""
        self.git(self.repo_dir, 'checkout', '-q', '-B', 'feature', 'main')
        self.commit(self.repo_dir, files, message)
        self.git(self.repo_dir, 'checkout', '-q', 'topic')
        return f"commit {self.id_of(self.repo_dir, 'feature')[:12]}"

    def tag(self, name, target='main', message='Plain', who='Test'):
        self.git(self.repo_dir, '-c', f'user.name={who}', 'tag', '-a', '-m', message, name, target)
        return f'tag {self.id_of(self.repo_dir, name)[:12]}'

    def test_a_branch_that_is_not_checked_out_is_read(self):
        commit = self.leave({'a.md': f'one\n{FAKE}\n'}, f'Port\n\n{FAKE}\n')
        self.assertEqual(self.check(self.repo_dir).returncode, 0)
        self.assert_places(self.push(('refs/heads/feature', 'refs/heads/feature')), f'{commit}:3', 'a.md:2')
        self.assert_places(self.push(('refs/heads/main', 'refs/heads/main'), ('feature', 'refs/heads/other')), f'{commit}:3', 'a.md:2')

    def test_the_branch_that_is_checked_out_is_read_too_and_each_commit_once(self):
        commit = self.leave({'a.md': 'plain\n'}, f'Port {FAKE}')
        self.git(self.repo_dir, 'checkout', '-q', '-B', 'topic', 'feature')
        self.commit(self.repo_dir, {'b.md': f'{FAKE}\n'})
        self.assert_places(self.push(('refs/heads/feature', 'refs/heads/one'), ('topic~1', 'refs/heads/two')), f'{commit}:1', 'b.md:1')

    def test_what_main_has_is_not_read_again(self):
        self.git(self.repo_dir, 'checkout', '-q', 'main')
        self.commit(self.repo_dir, {'old.md': f'{FAKE}\n'}, f'Port {FAKE}')
        self.git(self.repo_dir, 'checkout', '-q', '-B', 'topic')
        commit = self.leave({'old.md': f'one\n{FAKE}\n'})
        self.assertEqual(self.push(('main', 'refs/heads/copy')).returncode, 0)
        self.assertIn(commit, self.assert_places(self.push(('feature', 'refs/heads/feature')), 'old.md:2').stdout)

    def test_without_a_ref_the_range_is_read_as_before(self):
        self.assertEqual(self.check_lines('').returncode, 0)
        self.assertEqual(self.check(self.repo_dir, stdin='read only with --pushed\n').returncode, 0)
        self.commit(self.repo_dir, {'a.md': f'{FAKE}\n'}, f'Port {FAKE}')
        self.assertEqual(self.check_lines('').stdout, self.check(self.repo_dir).stdout)
        self.assertEqual(self.check_lines('').returncode, 1)

    def test_the_last_line_needs_no_line_break(self):
        commit = self.leave({'a.md': 'plain\n'}, f'Port {FAKE}')
        self.assert_places(self.check_lines(f"feature {self.id_of(self.repo_dir, 'feature')} refs/heads/feature {self.GONE}"), f'{commit}:1')

    def test_a_tag_on_an_old_commit_is_read_whole(self):
        for expected, line, settings in (
            ('tag message contains', 3, {'message': f'Subject\n\n{FAKE}\n'}),
            ('tagger of tag', 1, {'who': FAKE.title()}),
        ):
            with self.subTest(expected=expected):
                tag = self.tag('v1', **settings)
                result = self.assert_places(self.push(('refs/tags/v1', 'refs/tags/v1')), f'{tag}:{line}')
                self.assertIn(expected, result.stdout)
                self.git(self.repo_dir, 'tag', '-d', 'v1')

    def test_a_tag_of_a_tag_and_a_tag_below_another_name_are_read(self):
        inner = self.tag(FAKE, message=f'Port {FAKE}')
        self.tag('outer', target=FAKE)
        places = [f'{inner}:1', f'{inner}:1']
        result = self.assert_places(self.push(('refs/tags/outer', 'refs/tags/outer')), *places)
        self.assertIn(f'tag of {inner} contains', result.stdout)
        self.assert_places(self.push((FAKE, 'refs/tags/v1'), ('outer', 'refs/tags/v2')), *places)

    def test_a_tag_brings_the_commits_that_it_leads_to(self):
        commit = self.leave({'a.md': 'plain\n'}, f'Port {FAKE}')
        self.tag('v1', target='feature')
        self.assert_places(self.push(('refs/tags/v1', 'refs/tags/v1')), f'{commit}:1')

    def test_the_name_of_a_ref_is_read_as_the_remote_gets_it(self):
        main = self.id_of(self.repo_dir, 'main')[:12]
        for name in (f'refs/heads/{FAKE}', f'refs/tags/v1-{FAKE.upper()}', f'refs/heads/\u00a0a\u2028b/{FAKE}'):
            with self.subTest(name=name):
                result = self.push(('main', 'refs/heads/plain'), ('main', name))
                self.assert_places(result, '<path withheld: contains codename #1 of the list>:1')
                self.assertIn(f'name of the pushed ref for {main} contains', result.stdout)
        self.git(self.repo_dir, 'branch', FAKE)
        self.assertEqual(self.push((f'refs/heads/{FAKE}', 'refs/heads/plain')).returncode, 0)

    def test_a_deletion_publishes_nothing(self):
        for gone in (self.GONE, '0' * 64):
            line = f'(delete) {gone} refs/heads/{FAKE} {self.id_of(self.repo_dir, "main")}\n'
            self.assertEqual(self.check_lines(line).returncode, 0)
        commit = self.leave({'a.md': 'plain\n'}, f'Port {FAKE}')
        self.assert_places(self.check_lines(f"{line}feature {self.id_of(self.repo_dir, 'feature')} refs/heads/feature {self.GONE}\n"), f'{commit}:1')

    def test_a_line_that_is_not_one_of_a_push_fails(self):
        main = self.id_of(self.repo_dir, 'main')
        good = f'main {main} refs/heads/main {self.GONE}\n'
        bad = ('', FAKE, f'main {main} refs/heads/{FAKE}', f'a main {main} {FAKE} {main}', f'a {main} {FAKE} {main} b', f'main {main}  {self.GONE}', f'{FAKE} HEAD b c', f'a --max-count=0 {FAKE} c', f'a ^{main} {FAKE} c', f'a {main[:12]} {FAKE} c')
        for number, text in ((1, '\n'), (1, FAKE), *((2, f'{good}{line}\n{good}') for line in bad)):
            with self.subTest(text=text):
                result = self.check_lines(text)
                self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
                self.assertIn(f'line {number} of standard input', result.stderr)
                self.assertNotIn('none found', result.stdout)

    def test_an_id_that_leads_to_no_commit_fails(self):
        self.tag('file', target='main:README.md')
        self.tag('folder', target='main^{tree}')
        for oid in ('1' * 40, *(self.id_of(self.repo_dir, name) for name in ('file', 'folder', 'main:README.md', 'main^{tree}'))):
            with self.subTest(oid=oid):
                result = self.check_lines(f'{FAKE} {oid} refs/tags/{FAKE} {self.GONE}\n')
                self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
                self.assertIn(oid[:12], result.stderr)
                self.assertIn('Push a commit, or a tag of a commit.', result.stderr)
                self.assertNotIn('none found', result.stdout)


class RealPushCase(PushCase):
    """A real push into a bare repository, through the hook and these Lefthook jobs of this repository."""

    JOBS = ()

    def setUp(self):
        super().setUp()
        self.repo_dir = self.repo()
        self.git(self.repo_dir, 'checkout', '-q', 'main')
        self.install(self.repo_dir, '.githooks/pre-push')
        self.commit(self.repo_dir, {})
        self.remote = self.tmp / 'remote.git'
        self.git(self.repo_dir, 'init', '-q', '--bare', str(self.remote))
        self.git(self.repo_dir, 'remote', 'add', 'origin', str(self.remote))
        self.git(self.repo_dir, 'push', '-q', 'origin', 'main', f'main:{FAKE}')
        hook = self.tmp / 'hooks/pre-push'
        hook.parent.mkdir()
        self.git(self.repo_dir, 'config', 'core.hooksPath', str(hook.parent))
        hook.write_text('#!/bin/sh\nexec .githooks/pre-push "$@" ' + ' '.join(f'--job "{job}"' for job in self.JOBS) + '\n')
        hook.chmod(0o755)

    def push(self, *refs):
        """Push, and return what was said and the names of the refs that the remote has."""
        result = subprocess.run(['git', 'push', 'origin', *refs], capture_output=True, text=True, cwd=self.repo_dir, env=clean_env(MOLLY_SCRUB_MAP=str(self.list)))
        there = subprocess.run(['git', 'for-each-ref', '--format=%(refname:short)'], capture_output=True, text=True, cwd=self.remote, env=clean_env()).stdout.split()
        return result, there


class PushTest(RealPushCase):
    JOBS = ('private codenames',)

    def test_a_branch_that_is_not_checked_out_is_refused_and_a_plain_one_arrives(self):
        self.git(self.repo_dir, 'checkout', '-q', '-b', 'feature')
        self.commit(self.repo_dir, {'a.md': 'plain\n'}, 'Plain')
        self.git(self.repo_dir, 'branch', 'plain')
        self.commit(self.repo_dir, {'a.md': f'{FAKE}\n'})
        self.git(self.repo_dir, 'checkout', '-q', 'main')
        result, there = self.push('plain', 'feature')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('a.md:1: [molly-codename-leak]', result.stdout + result.stderr)
        self.assertNotIn(FAKE, result.stdout + result.stderr)
        self.assertEqual(there, ['main', FAKE])
        result, there = self.push('plain')
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn('none found', result.stdout + result.stderr)
        self.assertEqual(there, ['main', 'plain', FAKE])

    def test_a_tag_is_refused_and_a_branch_with_the_word_in_its_name_can_go(self):
        self.git(self.repo_dir, 'tag', '-a', '-m', f'Port {FAKE}', 'v1')
        result, there = self.push('v1')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('tag message contains private codename #1 ', result.stdout + result.stderr)
        self.assertEqual(there, ['main', FAKE])
        result, there = self.push(f':{FAKE}')
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(there, ['main'])


class NoLeakTest(Workdir):
    """The word list must never reach stdout or stderr, in a name, a message or a line, run
    directly or through the lefthook job. A path that holds a codename is withheld."""

    def setUp(self):
        super().setUp()
        self.repo_dir = self.repo()
        self.git(self.repo_dir, 'update-ref', 'refs/remotes/origin/main', 'main')
        self.install(self.repo_dir)

    def outputs(self):
        """Both ways of running the codename check, as (label, completed process)."""
        env = {'MOLLY_SCRUB_MAP': str(self.list)}
        direct = subprocess.run(['python3', 'bin/molly-gate-checks', 'codename', '--range', 'origin/main..HEAD'], capture_output=True, text=True, cwd=self.repo_dir, env=clean_env(**env))
        lefthook = shutil.which('lefthook')
        self.assertIsNotNone(lefthook, 'lefthook is not on PATH. brew install lefthook')
        job = subprocess.run([lefthook, 'run', 'pre-push', '--force', '--no-auto-install', '--job', 'private codenames'], stdin=subprocess.DEVNULL, capture_output=True, text=True, cwd=self.repo_dir, env=clean_env(**env))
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

    def test_a_name_with_dots_and_a_diff_without_prefixes_change_nothing(self):
        repo = self.repo()
        self.git(repo, 'config', 'diff.noprefix', 'true')
        self.commit(repo, {'crates/molly-core/src/gr\u00fcn.rs': 'pub fn a() {}\n#[cfg(test)]\nmod tests {}\n'})
        result = run(['tests', '--range', 'main..HEAD'], cwd=repo)
        self.assertIn('1 production file(s) changed with 0 test file(s) and 1 inline test module(s)', result.stdout)

    def test_no_production_change_still_prints_a_line(self):
        repo = self.repo()
        self.commit(repo, {'docs/a.md': 'x\n'})
        result = run(['tests', '--range', 'main..HEAD'], cwd=repo)
        self.assertEqual(result.returncode, 0)
        self.assertIn('Nothing to review', result.stdout)


# Stands for npm: it joins a page source, a font and a package into one file, as a build would, and
# it writes into node_modules, as Vite does.
NPM = """#!/bin/sh
[ "$1" = --version ] && { echo 10.0.0; exit 0; }
[ "$*" = 'run build' ] || { echo "unexpected npm $*" >&2; exit 64; }
grep -q 'makes nothing' resources/js/app.jsx && exit 0
mkdir -p resources/dist/.vite
: > node_modules/.cache
cat resources/js/app.jsx resources/fonts/font.bin node_modules/dep/index.js > resources/dist/app.js
echo '{}' > resources/dist/.vite/manifest.json
grep -q 'wait here' resources/js/app.jsx && { pwd > "$STARTED"; sleep 60; }
grep -q 'syntax error' resources/js/app.jsx && { echo 'app.jsx: cannot parse' >&2; exit 1; }
[ "$NODE_ENV" = production ]
"""
FONT = b'\x00\xff\r\nfont\r'


class PageBuildTest(Workdir):
    """molly-gate-checks ui, with a small script in place of npm."""

    @classmethod
    def setUpClass(cls):
        # Every push waits for these tests, so the repository is made once, and each test works in a copy.
        cls.first = cls()
        Workdir.setUp(cls.first)
        cls.addClassCleanup(cls.first.doCleanups)
        cls.first.make_repository()

    def setUp(self):
        super().setUp()
        self.tools = self.tmp / 'tools'
        self.folders = self.tmp / 'folders'
        self.tools.mkdir()
        self.folders.mkdir()
        for name, text in {'npm': NPM, 'node': '#!/bin/sh\necho v22.0.0\n'}.items():
            (self.tools / name).write_text(text)
            (self.tools / name).chmod(0o755)
        self.repo_dir = shutil.copytree(self.first.repo_dir, self.tmp / 'repo')

    def make_repository(self):
        self.repo_dir = self.repo()
        self.git(self.repo_dir, 'checkout', '-q', 'main')
        self.commit(self.repo_dir, {'.gitignore': 'node_modules/\n', 'package.json': '{}', 'package-lock.json': self.lock(), **self.pages('one')})
        self.git(self.repo_dir, 'checkout', '-q', '-B', 'topic')
        modules = self.repo_dir / 'node_modules'
        (modules / 'dep').mkdir(parents=True)
        (modules / 'dep/index.js').write_text('dep 1\n')
        (modules / '.package-lock.json').write_text(self.lock())

    def lock(self, dep='1.0.0', **more):
        packages = {'node_modules/dep': {'version': dep}, **more}
        return json.dumps({'packages': packages})

    def pages(self, source, built=None):
        """A page source, a font, and the files that the build makes from them."""
        font = self.repo_dir / 'resources/fonts/font.bin'
        font.parent.mkdir(parents=True, exist_ok=True)
        font.write_bytes(FONT)
        dist = self.repo_dir / 'resources/dist'
        (dist / '.vite').mkdir(parents=True, exist_ok=True)
        (dist / 'app.js').write_bytes(f'{built or source}\n'.encode() + FONT + b'dep 1\n')
        return {'resources/js/app.jsx': f'{source}\n', 'resources/dist/.vite/manifest.json': '{}\n'}

    def env(self, **extra):
        return clean_env(MOLLY_SCRUB_MAP=str(self.list), TMPDIR=str(self.folders), STARTED=str(self.tmp / 'started'), PATH=f"{self.tools}{os.pathsep}{os.environ['PATH']}", **extra)

    def check(self, **extra):
        return subprocess.run([str(SCRIPT), 'ui', '--range', 'main..HEAD'], capture_output=True, text=True, cwd=self.repo_dir, env=self.env(**extra))

    def assert_fails(self, result, *expected):
        self.assertNotEqual(result.returncode, 0, result.stdout)
        for text in expected:
            self.assertIn(text, result.stdout + result.stderr)
        self.assertEqual(list(self.folders.iterdir()), [], 'the temporary folder is still there')

    def test_a_push_without_a_page_file_builds_nothing(self):
        shutil.rmtree(self.repo_dir / 'node_modules')
        self.commit(self.repo_dir, {'src/Thing.php': '<?php\n', 'docs/package.json': '{}', 'resources/views/layout.blade.php': 'x\n', 'resources/dist.md': 'x\n'})
        result = self.check()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn('no page file changed', result.stdout)

    def test_every_kind_of_page_file_starts_the_check(self):
        shutil.rmtree(self.repo_dir / 'node_modules')
        for name in ('resources/js/a/b.jsx', 'resources/js/\u00e9.jsx', 'resources/css/app.css', 'resources/fonts/OFL.txt', 'resources/dist/app.js', 'vite.config.js', 'package.json', 'package-lock.json'):
            self.commit(self.repo_dir, {name: f'changed {name}\n'})
            self.assert_fails(self.check(), 'npm ci')
            self.git(self.repo_dir, 'reset', '-q', '--hard', 'main')

    def test_a_deleted_page_file_starts_the_check(self):
        self.git(self.repo_dir, 'rm', '-q', 'resources/dist/app.js')
        self.git(self.repo_dir, 'commit', '-q', '-m', 'Delete')
        self.assert_fails(self.check(), 'resources/dist/app.js: made by npm run build, but not committed')

    def test_a_page_file_that_moves_away_starts_the_check(self):
        (self.repo_dir / 'docs').mkdir()
        self.git(self.repo_dir, 'mv', 'resources/js/app.jsx', 'docs/app.jsx')
        self.git(self.repo_dir, 'commit', '-q', '-m', 'Move')
        self.assert_fails(self.check(), 'resources/dist/app.js')

    def test_the_committed_build_passes_and_the_folder_is_removed(self):
        self.commit(self.repo_dir, self.pages('two'))
        result = self.check(NODE_ENV='development')
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn('2 files', result.stdout)
        self.assertEqual(list(self.folders.iterdir()), [])

    def test_a_stale_build_fails_and_names_the_file_and_the_tools(self):
        self.commit(self.repo_dir, self.pages('two', built='one'))
        result = self.check()
        self.assert_fails(result, 'resources/dist/app.js: not the bytes that npm run build makes', 'npm run build', 'v22.0.0', '10.0.0')
        self.assertNotIn('manifest.json', result.stdout)

    def test_a_committed_file_that_the_build_does_not_make_fails(self):
        self.commit(self.repo_dir, {**self.pages('two'), 'resources/dist/old.js': 'old\n'})
        self.assert_fails(self.check(), 'resources/dist/old.js: committed, but npm run build does not make it')

    def test_it_builds_the_last_commit_and_not_the_working_tree(self):
        self.commit(self.repo_dir, self.pages('two'))
        (self.repo_dir / 'resources/js/app.jsx').write_text('three\n')
        self.assertEqual(self.check().returncode, 0)
        self.git(self.repo_dir, 'checkout', '-q', '.')
        self.commit(self.repo_dir, {'resources/js/app.jsx': 'three\n'})
        self.pages('three')
        self.assert_fails(self.check(), 'resources/dist/app.js')

    def test_it_changes_nothing_in_the_working_tree(self):
        def files():
            return {path: path.read_bytes() for path in self.repo_dir.rglob('*') if path.is_file() and '.git' not in path.parts}

        for pages in (self.pages('two'), self.pages('three', built='two'), self.pages('syntax error')):
            self.commit(self.repo_dir, pages)
            (self.repo_dir / 'resources/css').mkdir(exist_ok=True)
            (self.repo_dir / 'resources/css/app.css').write_text('not committed\n')
            before = files()
            self.check()
            self.assertEqual(files(), before)
            (self.repo_dir / 'resources/css/app.css').unlink()

    def test_a_failed_build_fails_and_shows_why(self):
        self.commit(self.repo_dir, self.pages('syntax error'))
        self.assert_fails(self.check(), 'npm run build failed', 'cannot parse')

    def test_a_build_that_makes_nothing_fails(self):
        self.git(self.repo_dir, 'rm', '-q', '-r', 'resources/dist')
        self.commit(self.repo_dir, {'resources/js/app.jsx': 'makes nothing\n'})
        self.assert_fails(self.check(), 'npm run build failed')

    def test_a_path_with_a_codename_is_withheld(self):
        self.commit(self.repo_dir, {**self.pages('two'), f'resources/dist/{FAKE}.js': 'old\n'})
        result = self.check()
        self.assert_fails(result, 'path withheld')
        self.assertNotIn(FAKE, result.stdout + result.stderr)

    def test_missing_node_modules_fails_and_names_the_command(self):
        self.commit(self.repo_dir, self.pages('two'))
        shutil.rmtree(self.repo_dir / 'node_modules')
        self.assert_fails(self.check(), 'node_modules is missing', 'Run npm ci')

    def test_a_package_raised_in_the_lock_file_only_fails(self):
        self.commit(self.repo_dir, {'package-lock.json': self.lock('1.1.0')})
        self.assert_fails(self.check(), 'Run npm ci', 'dep: 1.0.0 installed, 1.1.0 in package-lock.json')

    def test_packages_are_compared_with_the_lock_file_of_the_commit(self):
        self.commit(self.repo_dir, self.pages('two'))
        (self.repo_dir / 'package-lock.json').write_text(self.lock('1.1.0'))
        self.assertEqual(self.check().returncode, 0)
        self.git(self.repo_dir, 'commit', '-q', '-a', '-m', 'Raise dep')
        (self.repo_dir / 'package-lock.json').write_text(self.lock())
        self.assert_fails(self.check(), 'dep: 1.0.0 installed, 1.1.0 in package-lock.json')

    def test_an_added_or_removed_package_fails_and_one_for_another_system_does_not(self):
        # npm lists the project itself, under an empty name, only in package-lock.json. A linked package has no version.
        linked = {'node_modules/linked': {'resolved': '../linked', 'link': True}}
        (self.repo_dir / 'node_modules/.package-lock.json').write_text(self.lock(**linked))
        locked = {'': {'version': '9.0.0'}, 'node_modules/other-system': {'version': '3.0.0', 'optional': True}, **linked}
        self.commit(self.repo_dir, {'package-lock.json': self.lock(**locked)})
        self.assertEqual(self.check().returncode, 0)
        self.commit(self.repo_dir, {'package-lock.json': self.lock(**locked, **{'node_modules/new': {'version': '2.0.0'}})})
        self.assert_fails(self.check(), 'new: not installed, 2.0.0 in package-lock.json')
        self.commit(self.repo_dir, {'package-lock.json': json.dumps({'packages': {}})})
        self.assert_fails(self.check(), 'dep: 1.0.0 installed, not in package-lock.json')

    def test_a_killed_check_leaves_no_folder(self):
        self.commit(self.repo_dir, self.pages('wait here'))
        started = self.tmp / 'started'
        process = subprocess.Popen([str(SCRIPT), 'ui', '--range', 'main..HEAD'], cwd=self.repo_dir, env=self.env(), start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.wait_for(started.exists)
        self.assertEqual(len(list(self.folders.iterdir())), 1)
        os.killpg(process.pid, signal.SIGKILL)
        process.wait()
        self.wait_for(lambda: list(self.folders.iterdir()) == [])

    def wait_for(self, condition):
        deadline = time.monotonic() + 20
        while not condition():
            self.assertLess(time.monotonic(), deadline, 'waited 20 s')
            time.sleep(0.05)

    def test_the_push_job_refuses_a_stale_build(self):
        self.git(self.repo_dir, 'update-ref', 'refs/remotes/origin/main', 'main')
        self.install(self.repo_dir)
        self.commit(self.repo_dir, self.pages('two'))
        job = ['lefthook', 'run', 'pre-push', '--force', '--no-auto-install', '--job', 'built page files']
        result = subprocess.run(job, capture_output=True, text=True, cwd=self.repo_dir, env=self.env())
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn('is what npm run build makes', result.stdout + result.stderr)
        self.commit(self.repo_dir, self.pages('three', built='two'))
        self.assert_fails(subprocess.run(job, capture_output=True, text=True, cwd=self.repo_dir, env=self.env()), 'resources/dist/app.js')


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
