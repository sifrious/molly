"""Tests for `molly-gate-checks gate-tests`, the job that runs the gate check tests only when a gate file changed (MME-9721).

Each test works in a temporary repository with its own copy of the check and a small suite in tests/Gates. The suite
writes suite-ran.txt when it runs, so a test can see whether the job ran it. The real suite never runs inside these
repositories, so the job does not recurse.

Run: python3 -m unittest discover -s tests/Gates -p 'test_*.py'
"""
import subprocess
import unittest

from test_gate_checks import Workdir, clean_env

SKIPPED = 'molly-gate-checks gate-tests: no gate check file changed. Gate check tests skipped.'

MARKER = '''import unittest
from pathlib import Path


class Marker(unittest.TestCase):
    def test_marker(self):
        Path('suite-ran.txt').write_text('ran\\n')
'''

FAILING = '''import unittest


class Marker(unittest.TestCase):
    def test_marker(self):
        self.fail('broken on purpose')
'''

# One path of each kind that the job must treat as a gate file.
GATE_FILES = [
    'bin/molly-gate-checks',
    'bin/molly_gate_reads.py',
    'bin/molly-semgrep',
    'lefthook.yml',
    '.semgrep/new-rule.yml',
    '.githooks/pre-push',
    'tests/Gates/test_new.py',
]

# Paths that do not decide a push check, and a name that only starts like a gate file.
OTHER_FILES = [
    'README.md',
    'src/Thing.php',
    'tests/Unit/ThingTest.php',
    'bin/molly-docs-check',
    'resources/js/app.js',
    'bin/molly-gate-checks-old',
    'tests/Gatesx/test_other.py',
]


class GateTestsJobTest(Workdir):
    def setUp(self):
        super().setUp()
        self.repo_dir = self.tmp / 'repo'
        self.repo_dir.mkdir()
        self.git(self.repo_dir, 'init', '-q', '-b', 'main')
        self.git(self.repo_dir, 'config', 'user.name', 'Test')
        self.git(self.repo_dir, 'config', 'user.email', 'test@example.com')
        self.install(self.repo_dir)
        self.commit(self.repo_dir, {'README.md': 'base\n', 'tests/Gates/test_marker.py': MARKER, 'tests/Gates/test_extra.py': MARKER})
        self.git(self.repo_dir, 'checkout', '-q', '-b', 'topic')

    def gate(self, *args):
        return subprocess.run([str(self.repo_dir / 'bin/molly-gate-checks'), 'gate-tests', *args], capture_output=True, text=True, cwd=self.repo_dir, env=clean_env())

    def on_branch_from_main(self, name):
        self.git(self.repo_dir, 'checkout', '-q', 'main')
        self.git(self.repo_dir, 'checkout', '-q', '-B', name)

    def suite_ran(self):
        return (self.repo_dir / 'suite-ran.txt').exists()

    def test_a_range_that_changes_only_other_files_skips_the_suite(self):
        for number, name in enumerate(OTHER_FILES):
            with self.subTest(name=name):
                self.on_branch_from_main(f'other-{number}')
                self.commit(self.repo_dir, {name: 'changed\n'})
                result = self.gate('--range', 'main..HEAD')
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertEqual(result.stdout, SKIPPED + '\n')
                self.assertEqual(result.stderr, '')
                self.assertFalse(self.suite_ran())

    def test_a_gate_file_of_each_kind_runs_the_suite(self):
        for number, name in enumerate(GATE_FILES):
            with self.subTest(name=name):
                self.on_branch_from_main(f'gate-{number}')
                text = (self.repo_dir / name).read_text() + '\n# changed\n' if (self.repo_dir / name).exists() else '# changed\n'
                self.commit(self.repo_dir, {name: text})
                result = self.gate('--range', 'main..HEAD')
                self.assertNotIn(SKIPPED, result.stdout)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertRegex(result.stderr, r'Ran [1-9]\d* test')

    def test_the_suite_runs_in_the_repository_root(self):
        self.on_branch_from_main('root')
        self.commit(self.repo_dir, {'bin/molly-semgrep': '# changed\n'})
        result = self.gate('--range', 'main..HEAD')
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertTrue(self.suite_ran())

    def test_a_deleted_gate_file_runs_the_suite(self):
        self.on_branch_from_main('deleted')
        self.git(self.repo_dir, 'rm', '-q', 'tests/Gates/test_extra.py')
        self.git(self.repo_dir, 'commit', '-q', '-m', 'Remove a gate test')
        result = self.gate('--range', 'main..HEAD')
        self.assertNotIn(SKIPPED, result.stdout)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertTrue(self.suite_ran())

    def test_a_gate_change_in_an_earlier_commit_of_the_range_runs_the_suite(self):
        self.on_branch_from_main('earlier')
        self.commit(self.repo_dir, {'lefthook.yml': 'changed\n# changed\n'}, 'Change the hooks')
        self.commit(self.repo_dir, {'README.md': 'later\n'}, 'Change the readme')
        result = self.gate('--range', 'main..HEAD')
        self.assertNotIn(SKIPPED, result.stdout)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertTrue(self.suite_ran())

    def test_a_range_that_cannot_be_read_runs_the_suite(self):
        # The repository has no origin, so origin/main does not exist. The job must not skip.
        self.on_branch_from_main('unreadable')
        self.commit(self.repo_dir, {'README.md': 'later\n'})
        for value in ('origin/main..HEAD', 'main', 'nosuch..HEAD'):
            with self.subTest(range=value):
                (self.repo_dir / 'suite-ran.txt').unlink(missing_ok=True)
                result = self.gate('--range', value)
                self.assertNotIn(SKIPPED, result.stdout)
                self.assertIn('cannot be read, so the gate check tests run', result.stderr)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertTrue(self.suite_ran())

    def test_a_failing_suite_fails_the_job_with_its_exit_code(self):
        self.on_branch_from_main('failing')
        self.commit(self.repo_dir, {'tests/Gates/test_marker.py': FAILING})
        result = self.gate('--range', 'main..HEAD')
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn('FAILED', result.stderr)
        self.assertNotIn(SKIPPED, result.stdout)


if __name__ == '__main__':
    unittest.main()
