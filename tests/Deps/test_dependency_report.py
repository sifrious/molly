"""Tests for bin/molly-dependency-report (MME-9632).

Run: python3 -m unittest discover -s tests/Deps -p 'test_*.py'
"""
import importlib.machinery
import importlib.util
import json
import os
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
SCRIPT = ROOT / 'bin' / 'molly-dependency-report'

loader = importlib.machinery.SourceFileLoader('molly_dependency_report', str(SCRIPT))
spec = importlib.util.spec_from_loader(loader.name, loader)
report = importlib.util.module_from_spec(spec)
loader.exec_module(report)

COMPOSER = json.dumps({'locked': [
    {'name': 'laravel/framework', 'version': 'v13.1.0', 'latest': 'v13.2.0', 'latest-status': 'semver-safe-update'},
    {'name': 'pestphp/pest', 'version': 'v4.0.0', 'latest': 'v5.0.0', 'latest-status': 'update-possible'},
    {'name': 'sifrious/aleph', 'version': 'dev-main', 'latest': 'dev-main', 'latest-status': 'semver-safe-update'},
    {'name': 'sifrious/rabo', 'version': 'v1.0.0', 'latest': 'v1.1.0', 'latest-status': 'semver-safe-update'},
    {'name': 'acme/thing', 'version': '1.0.0', 'latest': '1.0.0', 'latest-status': 'up-to-date'},
    {'name': 'acme/old', 'version': '1.0.0', 'latest': '1.0.1', 'latest-status': 'semver-safe-update', 'abandoned': True},
]})

CARGO = """    Updating crates.io index
     Locking 2 packages to highest Rust 1.85 compatible versions
   Unchanged icu_collections v2.1.1 (available: v2.4.0, requires Rust 1.88)
   Unchanged jsonschema v0.64.1 (available: v0.65.0)
    Updating serde v1.0.229 -> v1.0.230
warning: not updating lockfile due to dry run
"""


def run(args=(), **env):
    environment = {k: v for k, v in os.environ.items() if not k.startswith('GIT_')}
    environment.update(env)
    return subprocess.run([sys.executable, str(SCRIPT), *args], capture_output=True, text=True, cwd=ROOT, env=environment)


class ParseTest(unittest.TestCase):
    def test_composer_groups_pins_and_skips_up_to_date(self):
        rows = {r['name']: r for r in report.parse_composer(COMPOSER)}
        self.assertNotIn('acme/thing', rows)
        self.assertEqual(rows['laravel/framework']['group'], 'Laravel framework')
        self.assertEqual(rows['pestphp/pest']['group'], 'dev tools')
        self.assertEqual(rows['acme/old']['group'], 'other Composer packages')
        self.assertEqual(rows['acme/old']['note'], 'abandoned')

    def test_sifrious_packages_are_their_own_group_and_pins_are_marked(self):
        rows = {r['name']: r for r in report.parse_composer(COMPOSER)}
        self.assertEqual(rows['sifrious/aleph']['group'], 'sifrious packages')
        self.assertTrue(rows['sifrious/aleph']['pinned'])
        self.assertFalse(rows['sifrious/rabo']['pinned'])
        self.assertIn('not moved without an explicit group rule', report.markdown(list(rows.values()), 'now', 'abc1234'))

    def test_cargo_lines(self):
        rows = {r['name']: r for r in report.parse_cargo(CARGO)}
        self.assertEqual(rows['serde']['status'], 'lockfile update')
        self.assertEqual((rows['serde']['from'], rows['serde']['to']), ('1.0.229', '1.0.230'))
        self.assertEqual(rows['icu_collections']['to'], '2.4.0')
        self.assertEqual(rows['icu_collections']['note'], 'requires Rust 1.88')
        self.assertEqual(rows['jsonschema']['status'], 'needs Cargo.toml change')
        self.assertEqual(len(rows), 3)

    def test_pin_detection(self):
        for version in ('dev-main', 'dev-feature', '1.x-dev#abcdef1', 'abcdef1234567'):
            self.assertTrue(report.is_pinned(version), version)
        self.assertFalse(report.is_pinned('v1.2.3'))


class RunTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix='molly-deps-'))
        self.addCleanup(shutil.rmtree, self.tmp, True)

    def inputs(self):
        (self.tmp / 'c.json').write_text(COMPOSER)
        (self.tmp / 'k.txt').write_text(CARGO)
        return ['--composer-json', str(self.tmp / 'c.json'), '--cargo-output', str(self.tmp / 'k.txt')]

    def test_report_is_written_and_nothing_in_the_repo_changes(self):
        before = subprocess.run(['git', 'status', '--porcelain'], cwd=ROOT, capture_output=True, text=True).stdout
        result = run(self.inputs(), MOLLY_DEPS_REPORT_DIR=str(self.tmp / 'out'))
        self.assertEqual(result.returncode, 0, result.stderr)
        files = sorted(p.suffix for p in (self.tmp / 'out').iterdir())
        self.assertEqual(files, ['.json', '.md'])
        data = json.loads(next((self.tmp / 'out').glob('*.json')).read_text())
        self.assertEqual(data['status'], 'ok')
        self.assertEqual(len(data['updates']), 8)
        self.assertEqual(subprocess.run(['git', 'status', '--porcelain'], cwd=ROOT, capture_output=True, text=True).stdout, before)

    def test_busy_machine_skips_and_records_it(self):
        result = run([], MOLLY_DEPS_REPORT_DIR=str(self.tmp / 'out'), MOLLY_DEPS_MIN_FREE_GB='99999999')
        self.assertEqual(result.returncode, 75, result.stderr)
        self.assertIn('Skipped:', next((self.tmp / 'out').glob('*.md')).read_text())
        self.assertEqual(json.loads(next((self.tmp / 'out').glob('*.json')).read_text())['status'], 'skipped')

    def test_high_load_skips(self):
        result = run([], MOLLY_DEPS_REPORT_DIR=str(self.tmp / 'out'), MOLLY_DEPS_MAX_LOAD='-1', MOLLY_DEPS_MIN_FREE_GB='0')
        self.assertEqual(result.returncode, 75)
        self.assertIn('load average', result.stdout)

    def test_missing_tool_fails_and_writes_no_report(self):
        empty = self.tmp / 'empty-bin'
        empty.mkdir()
        result = run([], MOLLY_DEPS_REPORT_DIR=str(self.tmp / 'out'), MOLLY_DEPS_MIN_FREE_GB='0', MOLLY_DEPS_MAX_LOAD='9999', PATH=str(empty))
        self.assertEqual(result.returncode, 1)
        self.assertIn('is not on PATH', result.stderr)
        self.assertFalse((self.tmp / 'out').exists() and any((self.tmp / 'out').iterdir()))

    def test_plist_is_valid_weekly_and_local(self):
        result = subprocess.run([sys.executable, str(SCRIPT), '--print-plist'], capture_output=True, cwd=ROOT)
        plist = plistlib.loads(result.stdout)
        self.assertEqual(plist['StartCalendarInterval']['Weekday'], 1)
        self.assertEqual(plist['ProgramArguments'], [str(SCRIPT)])

    def test_no_workflows_and_no_hosted_updater_in_the_job(self):
        self.assertFalse((ROOT / '.github' / 'workflows').exists())
        source = SCRIPT.read_text().lower()
        for word in ('semgrep ci', 'api.github.com', 'mend.io', 'git push', 'gh pr'):
            self.assertNotIn(word, source)


if __name__ == '__main__':
    unittest.main()
