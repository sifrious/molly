"""Tests for `molly-gate-checks tested` (MME-9769): the push jobs test what the push brings.

The codename in these tests is a made-up word, as in test_gate_checks.py.
"""
import os
import subprocess

from test_gate_checks import FAKE, PushCase, RealPushCase, clean_env, run

GONE = '0' * 40


class TestedCase(PushCase):
    """A repository with `topic` checked out, one commit before `main`, and `feature` next to it."""

    def setUp(self):
        super().setUp()
        self.repo_dir = self.repo()
        self.git(self.repo_dir, 'checkout', '-q', 'main')
        self.commit(self.repo_dir, {'docs/guide.md': 'one\n', 'src/Thing.php': '<?php\n', '.gitignore': '*.log\n'}, 'Second')
        self.git(self.repo_dir, 'update-ref', 'refs/remotes/origin/main', 'main')
        for branch in ('feature', 'topic'):
            self.git(self.repo_dir, 'checkout', '-q', '-B', branch, 'main')
            self.commit(self.repo_dir, {f'docs/{branch}.md': 'new\n'}, f'Add {branch}')

    def short(self, name):
        return self.id_of(self.repo_dir, f'{name}^{{commit}}')[:12]

    def line(self, local, remote):
        return f'{local} {self.id_of(self.repo_dir, local)} {remote} {GONE}\n'

    def deletion(self):
        return f"(delete) {GONE} refs/heads/old {self.id_of(self.repo_dir, 'main')}\n"

    def ask(self, text, cwd=None):
        """Run the check with the lines that Git would give to the hook."""
        result = run(['tested'], cwd=cwd or self.repo_dir, stdin=text, MOLLY_SCRUB_MAP=str(self.list))
        self.assertNotIn(FAKE, (result.stdout + result.stderr).lower())
        return result

    def assert_passes(self, text, *said, cwd=None):
        result = self.ask(text, cwd)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        for line in said:
            self.assertIn(line, result.stdout.splitlines())
        return result

    def assert_refused(self, text, *lines, cwd=None):
        """The check fails, and these are the lines about a ref or a file."""
        result = self.ask(text, cwd)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertEqual([line for line in result.stdout.splitlines() if not line.startswith('molly-gate-checks tested: ')], list(lines))
        return result


class PushedCommitsAreTestedTest(TestedCase):
    """Each pushed ref leads to the commit that is checked out, or to one that main has."""

    def test_another_branch_is_refused_with_both_commits_and_a_way_out(self):
        result = self.assert_refused(
            self.line('refs/heads/feature', 'refs/heads/feature'),
            f"refs/heads/feature leads to {self.short('feature')}, and {self.short('topic')} is checked out.",
        )
        self.assertIn('Check out the commit of the ref, a worktree is enough, and push from there.', result.stdout)

    def test_what_is_checked_out_can_go_by_any_name(self):
        self.git(self.repo_dir, 'tag', 'light')
        self.git(self.repo_dir, 'tag', '-a', '-m', 'Plain', 'v1')
        self.git(self.repo_dir, 'tag', '-a', '-m', 'Plain', 'outer', 'v1')
        self.assert_passes(''.join(self.line(local, f'refs/heads/{n}') for n, local in enumerate(('topic', 'HEAD', 'light', 'v1', 'outer'))))
        self.git(self.repo_dir, 'checkout', '-q', '--detach', 'feature')
        self.assert_passes(self.line('HEAD', 'refs/heads/topic'))
        self.assert_refused(self.line('topic', 'refs/heads/topic'), f"refs/heads/topic leads to {self.short('topic')}, and {self.short('feature')} is checked out.")

    def test_what_main_has_can_go(self):
        self.git(self.repo_dir, 'tag', '-a', '-m', 'Plain', 'v1', 'main~1')
        self.assert_passes(self.line('main', 'refs/heads/copy') + self.line('main~1', 'refs/heads/older') + self.line('v1', 'refs/tags/v1'))

    def test_a_commit_below_the_one_that_is_checked_out_is_refused(self):
        self.commit(self.repo_dir, {'docs/more.md': 'more\n'})
        self.assert_refused(self.line('HEAD~1', 'refs/heads/main'), f"refs/heads/main leads to {self.short('HEAD~1')}, and {self.short('HEAD')} is checked out.")

    def test_only_the_refs_that_no_job_tests_are_named(self):
        self.git(self.repo_dir, 'tag', '-a', '-m', 'Plain', 'v1', 'feature')
        self.assert_refused(
            self.line('topic', 'refs/heads/topic') + self.deletion() + self.line('v1', 'refs/tags/v1') + self.line('main', 'refs/heads/copy') + self.line('feature', f'refs/heads/{FAKE}'),
            f"refs/tags/v1 leads to {self.short('feature')}, and {self.short('topic')} is checked out.",
            f"<path withheld: contains codename #1 of the list> leads to {self.short('feature')}, and {self.short('topic')} is checked out.",
        )

    def test_ten_refs_are_named_and_the_others_are_counted(self):
        wrong = f"leads to {self.short('feature')}, and {self.short('topic')} is checked out."
        one = self.line('feature', 'refs/heads/b')
        for count, more in ((10, []), (13, ['and 3 more'])):
            with self.subTest(count=count):
                self.assert_refused(''.join(one.replace('/b', f'/b{n}') for n in range(count)), *(f'refs/heads/b{n} {wrong}' for n in range(10)), *more)

    def test_a_push_without_a_ref_or_with_a_deletion_passes(self):
        for text in ('', self.deletion()):
            with self.subTest(text=text):
                self.assert_passes(text)

    def test_every_commit_of_a_push_that_passes_is_in_the_range_of_the_other_jobs(self):
        # The job `commit messages` reads origin/main..HEAD. A side branch that was merged comes with it.
        self.commit(self.repo_dir, {'docs/side.md': 'side\n'}, 'Side\n\nCloses MME-1')
        side = self.short('HEAD')
        self.git(self.repo_dir, 'checkout', '-q', 'feature')
        self.git(self.repo_dir, 'merge', '-q', '--no-ff', '-m', 'Merge', 'topic')
        self.assert_passes(self.line('feature', 'refs/heads/feature') + self.line('main~1', 'refs/heads/old'))
        result = run(['refs', '--range', 'origin/main..HEAD'], cwd=self.repo_dir)
        self.assertIn(f'commit {side}:3: ', result.stdout)
        pushed, read = (
            set(subprocess.run(['git', 'rev-list', *what], cwd=self.repo_dir, check=True, capture_output=True, text=True, env=clean_env()).stdout.split())
            for what in (('feature', 'main~1', '^origin/main'), ('origin/main..HEAD',))
        )
        self.assertEqual(len(pushed), 4)
        self.assertEqual(pushed - read, set())

    def test_a_worktree_is_compared_with_its_own_commit(self):
        other = self.tmp / 'other'
        self.git(self.repo_dir, 'worktree', 'add', '-q', str(other), 'feature')
        self.assert_passes(self.line('feature', 'refs/heads/feature'), cwd=other)
        self.assert_refused(self.line('topic', 'refs/heads/topic'), f"refs/heads/topic leads to {self.short('topic')}, and {self.short('feature')} is checked out.", cwd=other)

    def test_the_check_fails_when_it_cannot_compare(self):
        self.git(self.repo_dir, 'tag', '-a', '-m', 'Plain', 'file', 'main:docs/guide.md')
        for text, expected in ((self.line('file', 'refs/tags/file'), 'Push a commit, or a tag of a commit.'), ('no ref\n', 'line 1 of standard input')):
            with self.subTest(text=text):
                result = self.ask(text)
                self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
                self.assertIn(expected, result.stderr)
        self.git(self.repo_dir, 'update-ref', '-d', 'refs/remotes/origin/main')
        for text in ('', self.line('topic', 'refs/heads/topic')):
            with self.subTest(text=text):
                result = self.ask(text)
                self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
                self.assertIn('origin/main', result.stderr)


class FolderIsWhatIsPushedTest(TestedCase):
    """The push jobs read the files of the folder, so these have to be the ones of the commit."""

    def write(self, files):
        for name, text in files.items():
            path = self.repo_dir / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)

    def pushes(self):
        return self.line('topic', 'refs/heads/topic')

    def test_a_change_that_is_not_committed_is_refused_in_every_form(self):
        self.commit(self.repo_dir, {f'docs/{name}.md': f'{name} has this text\n' for name in ('changed', 'deleted', 'moved', 'staged')})
        self.write({'docs/changed.md': 'secret text\n', 'docs/staged.md': 'secret text\n', 'docs/added.md': 'secret text\n'})
        (self.repo_dir / 'docs/deleted.md').unlink()
        self.git(self.repo_dir, 'mv', 'docs/moved.md', 'docs/there.md')
        self.git(self.repo_dir, 'add', 'docs/staged.md', 'docs/added.md')
        names = ('docs/added.md', 'docs/changed.md', 'docs/deleted.md', 'docs/moved.md', 'docs/staged.md', 'docs/there.md')
        for text in (self.pushes(), '', self.deletion() + self.pushes(), self.line('main', 'refs/heads/copy') + self.pushes()):
            with self.subTest(text=text):
                result = self.assert_refused(text, *(f'Changed and not committed: {name}' for name in names))
                self.assertIn('Commit them, or push from a clean worktree.', result.stdout)
                self.assertNotIn('secret', result.stdout + result.stderr)

    def test_a_file_that_git_does_not_know_is_refused_in_a_folder_of_the_commit_only(self):
        # The folder lang/ is new in the commit that goes, so origin/main does not have it.
        self.commit(self.repo_dir, {'lang/de.md': 'x\n'})
        self.write({'lang/new.md': 'x\n', 'docs/new.md': 'secret text\n', 'src/New/Deep/One.php': '<?php\n', 'src/New/Two.php': '<?php\n', 'docs/run.log': 'x\n', 'notes.txt': 'secret text\n', 'scratch/docs/a.md': 'x\n', 'docs.md': 'x\n'})
        aside = [f'Git does not know {name}. It is in no folder of the commit, so it stops nothing.' for name in ('docs.md', 'notes.txt', 'scratch/')]
        result = self.assert_refused(self.pushes(), *aside, 'Git does not know: docs/new.md', 'Git does not know: lang/new.md', 'Git does not know: src/New/')
        self.assertIn('.gitignore or .git/info/exclude', result.stdout)
        self.assertNotIn('secret', result.stdout + result.stderr)
        (self.repo_dir / '.git/info/exclude').write_text('new.md\nsrc/New/\n')
        self.assert_passes(self.pushes(), *aside)

    def test_a_push_that_brings_no_new_commit_can_go_from_any_folder(self):
        self.write({'README.md': 'changed\n', 'docs/new.md': 'x\n'})
        self.git(self.repo_dir, 'tag', '-a', '-m', 'Plain', 'v1', 'main~1')
        for text in (self.deletion(), self.line('v1', 'refs/tags/v1'), self.deletion() + self.line('main', 'refs/heads/copy')):
            with self.subTest(text=text):
                self.assertNotIn('docs/new.md', self.assert_passes(text).stdout)

    def test_ten_files_are_named_and_the_others_are_counted(self):
        names = [f'docs/{n:02}.md' for n in range(12)]
        self.commit(self.repo_dir, dict.fromkeys(names, 'one\n'))
        self.write(dict.fromkeys(names, 'two\n'))
        self.write(dict.fromkeys((f'src/{n:02}.php' for n in range(11)), 'x\n'))
        self.write(dict.fromkeys((f'{n:02}.txt' for n in range(11)), 'x\n'))
        self.assert_refused(
            self.pushes(),
            *(f'Git does not know {n:02}.txt. It is in no folder of the commit, so it stops nothing.' for n in range(10)), 'and 1 more',
            *(f'Changed and not committed: {name}' for name in names[:10]), 'and 2 more',
            *(f'Git does not know: src/{n:02}.php' for n in range(10)), 'and 1 more',
        )

    def test_each_name_is_one_line_and_holds_no_codename(self):
        self.write({f'docs/{name}': 'x\n' for name in ('a\nb.md', 'grün.md', 'two words.md', f'{FAKE.title()}.md')})
        self.write({f'{FAKE}.txt': 'x\n'})
        withheld = '<path withheld: contains codename #1 of the list>'
        self.assert_refused(
            self.pushes(),
            f'Git does not know {withheld}. It is in no folder of the commit, so it stops nothing.',
            f'Git does not know: {withheld}',
            'Git does not know: docs/a\\nb.md',
            'Git does not know: docs/grün.md',
            'Git does not know: docs/two words.md',
        )

    def test_a_name_that_is_not_utf8_is_refused_and_not_an_error(self):
        # The disk of a Mac does not take such a name, so the file and its folder are in the commit only.
        blob = self.id_of(self.repo_dir, 'HEAD:README.md')
        self.git(self.repo_dir, 'update-index', '--add', '--cacheinfo', f"100644,{blob},{os.fsdecode(b'lang-' + bytes([0xff]))}/a.md")
        self.git(self.repo_dir, 'commit', '-q', '-m', 'Add a name')
        result = self.assert_refused(self.pushes(), 'Changed and not committed: lang-\ufffd/a.md')
        self.assertEqual(result.stderr, '')

    def test_settings_hide_nothing_and_the_check_writes_nothing(self):
        for name, value in (('status.showUntrackedFiles', 'no'), ('status.relativePaths', 'true'), ('status.branch', 'true'), ('core.quotePath', 'true')):
            self.git(self.repo_dir, 'config', name, value)
        os.utime(self.repo_dir / 'README.md', (1, 1))
        index = (self.repo_dir / '.git/index').read_bytes()
        self.assert_passes(self.pushes())
        self.assertEqual((self.repo_dir / '.git/index').read_bytes(), index)
        self.write({'docs/new.md': 'x\n', 'README.md': 'changed\n'})
        self.assert_refused(self.pushes(), 'Changed and not committed: README.md', 'Git does not know: docs/new.md', cwd=self.repo_dir / 'docs')

    def test_a_wrong_ref_and_a_changed_file_are_both_named(self):
        self.write({'README.md': 'changed\n'})
        self.assert_refused(
            self.line('feature', 'refs/heads/feature'),
            f"refs/heads/feature leads to {self.short('feature')}, and {self.short('topic')} is checked out.",
            'Changed and not committed: README.md',
        )


class RealPushTest(RealPushCase):
    """Git starts the hook, the hook starts Lefthook, and Lefthook gives the refs to both jobs that read them."""

    JOBS = ('pushed commits are tested', 'private codenames')

    def assert_stopped(self, *refs, why):
        result, there = self.push(*refs)
        said = result.stdout + result.stderr
        self.assertNotEqual(result.returncode, 0, said)
        self.assertIn(why, said)
        self.assertNotIn(FAKE, said)
        self.assertEqual(there, ['main', FAKE])

    def assert_arrives(self, *refs, there):
        result, names = self.push(*refs)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(names, there)

    def test_only_what_is_checked_out_or_already_in_main_arrives(self):
        for branch in ('feature', 'topic'):
            self.git(self.repo_dir, 'checkout', '-q', '-B', branch, 'main')
            self.commit(self.repo_dir, {f'{branch}.md': 'new\n'})
        self.git(self.repo_dir, 'tag', 'v1', 'main~1')
        wrong = f"refs/heads/feature leads to {self.id_of(self.repo_dir, 'feature')[:12]}, and {self.id_of(self.repo_dir, 'topic')[:12]} is checked out."
        self.assert_stopped('feature', why=wrong)
        self.assert_stopped('--all', why=wrong)
        self.assert_stopped('topic~0:refs/heads/x', 'feature:refs/heads/feature', ':main', why=wrong)
        self.assert_arrives('HEAD:refs/heads/topic', 'v1', f':{FAKE}', there=['main', 'topic', 'v1'])
        self.git(self.repo_dir, 'checkout', '-q', 'feature')
        self.assert_arrives('feature', there=['feature', 'main', 'topic', 'v1'])

    def test_a_folder_that_is_not_the_commit_stops_a_new_commit_only(self):
        self.git(self.repo_dir, 'tag', 'v1', 'main~1')
        self.commit(self.repo_dir, {'README.md': 'two\n'})
        (self.repo_dir / 'README.md').write_text('three\n')
        (self.repo_dir / 'bin/new').write_text('x\n')
        (self.repo_dir / 'notes.txt').write_text('x\n')
        self.assert_stopped('main', why='Changed and not committed: README.md')
        self.assert_stopped('main', f':{FAKE}', why='Git does not know: bin/new')
        self.assert_arrives('v1', f':{FAKE}', there=['main', 'v1'])
        self.git(self.repo_dir, 'checkout', '-q', 'README.md')
        (self.repo_dir / 'bin/new').unlink()
        self.assert_arrives('main:next', there=['main', 'next', 'v1'])

    def test_each_job_gets_the_refs_of_the_push(self):
        self.git(self.repo_dir, 'tag', '-a', '-m', f'Port {FAKE}', 'v1')
        self.assert_stopped('v1', why='tag message contains private codename #1 ')
