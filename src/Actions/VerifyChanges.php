<?php

namespace Sifrious\Molly\Actions;

use DOMDocument;
use DOMNode;
use DOMXPath;
use Dotenv\Dotenv;
use Illuminate\Support\Facades\File;
use Sifrious\Molly\Execution\Sandbox;
use Sifrious\Molly\Settings\RunSettings;
use Sifrious\Molly\Workspace\Directory;
use Throwable;

class VerifyChanges
{
    /**
     * The workspace is read-only under isolation, so Laravel's writable folders
     * and its bootstrap caches live inside the throwaway folder of Pest.
     */
    private const LARAVEL_FOLDERS = [
        'storage/app/private',
        'storage/app/public',
        'storage/framework/cache/data',
        'storage/framework/sessions',
        'storage/framework/testing',
        'storage/framework/views',
        'storage/logs',
        'bootstrap/cache',
    ];

    public function __construct(private Sandbox $sandbox) {}

    /**
     * @return array{status: string, tests: int, assertions: int, failures: int, errors: int, skipped: int, output: string, command: list<string>, reason?: string, junit?: string}
     */
    public function handle(string $workspace, string $testPath, string $evidenceDirectory, RunSettings $settings): array
    {
        $pestDirectory = rtrim($evidenceDirectory, '/').'/pest-'.bin2hex(random_bytes(12));
        $junit = $pestDirectory.'/junit.xml';
        $command = [PHP_BINARY, $workspace.'/vendor/bin/pest', '--colors=never', '--fail-on-empty-test-suite', '--fail-on-skipped', '--fail-on-incomplete', '--fail-on-risky', '--fail-on-warning', '--cache-directory', $pestDirectory, '--log-junit', $junit, $testPath];
        $report = ['status' => 'failed', 'tests' => 0, 'assertions' => 0, 'failures' => 0, 'errors' => 0, 'skipped' => 0, 'output' => '', 'command' => $command, 'junit' => $junit];

        if (! is_file($workspace.'/vendor/bin/pest')) {
            return [...$report, 'reason' => 'pest_missing'];
        }

        if (! @mkdir($pestDirectory, 0700, true)) {
            return [...$report, 'reason' => 'evidence_directory_unwritable'];
        }

        $started = hrtime(true);
        $execution = $this->executePestProcess($workspace, $command, $pestDirectory, $settings->testTimeoutSeconds);
        $report = [...$report, 'exit_code' => $execution['exit_code'] ?? null,
            'stdout' => $execution['stdout'] ?? '', 'stderr' => $execution['stderr'] ?? '',
            'duration_ms' => (hrtime(true) - $started) / 1_000_000];
        if (isset($execution['isolation'])) {
            $report['isolation'] = $execution['isolation'];
        }
        if (($execution['reason'] ?? null) !== null) {
            return [...$report, 'output' => $execution['output'], 'reason' => $execution['reason']];
        }
        $report['output'] = $execution['output'];
        $successful = $execution['successful'];

        $counts = $this->readEvidence($junit, $workspace, $testPath);
        $report = [...$report, ...$counts];

        $reason = match (true) {
            isset($counts['reason']) => $counts['reason'],
            $report['tests'] === 0 => 'no_tests',
            $report['failures'] > 0 || $report['errors'] > 0 => 'tests_failed',
            $report['skipped'] > 0 => 'tests_skipped_or_incomplete',
            $report['assertions'] === 0 => 'no_assertions',
            ! $successful => 'test_process_failed',
            $this->outputReportsFailure($report['stdout']) => 'evidence_mismatch',
            ($report['identified_required_test'] ?? false) !== true => 'false_green',
            default => null,
        };

        return $reason === null ? [...$report, 'status' => 'passed'] : [...$report, 'reason' => $reason];
    }

    /**
     * Pest writes the JUnit file from the process that runs the project's
     * code, so that code can replace the file and exit 0. A failed test still
     * prints its FAIL and FAILED lines first. Code that also rewrites its
     * output is not caught here.
     * Output that the pattern cannot read counts as a failure.
     */
    private function outputReportsFailure(string $stdout): bool
    {
        return preg_match('/^\s+(?:FAIL|FAILED)\s+\S|^\s+Tests:\s.*\b\d+ (?:failed|errors?)\b/m', $stdout) !== 0;
    }

    /**
     * @param  list<string>  $command
     * @return array{output: string, successful: bool, isolation?: string, reason?: string, stdout?: string, stderr?: string, exit_code?: int}
     */
    private function executePestProcess(string $workspace, array $command, string $pestDirectory, mixed $testTimeoutSeconds): array
    {
        $laravel = $pestDirectory.'/laravel';
        try {
            $timeout = max(1, min(3600, (int) $testTimeoutSeconds));
            foreach (self::LARAVEL_FOLDERS as $folder) {
                Directory::ensure($laravel.'/'.$folder, 0700);
            }
            $env = [...$this->workspaceEnvironment(), ...self::laravelEnvironment($laravel)];
            $sandboxed = $this->sandbox->run(
                $workspace,
                [$pestDirectory],
                $command,
                $pestDirectory,
                $timeout,
                $env,
            );
            $execution = [
                'output' => $sandboxed['output'].$sandboxed['error'],
                'successful' => $sandboxed['exit_code'] === 0,
                'isolation' => $sandboxed['isolation'],
                'stdout' => $sandboxed['output'],
                'stderr' => $sandboxed['error'],
                'exit_code' => $sandboxed['exit_code'],
            ];

            return $sandboxed['timed_out'] ? [...$execution, 'reason' => 'test_timeout'] : $execution;
        } catch (Throwable $exception) {
            return [
                'output' => $exception->getMessage(),
                'successful' => false,
                'reason' => 'test_process_failed',
            ];
        } finally {
            self::deleteLaravel($laravel);
        }
    }

    /**
     * @return array<string, string>
     */
    private static function laravelEnvironment(string $laravel): array
    {
        return [
            'LARAVEL_STORAGE_PATH' => $laravel.'/storage',
            'APP_SERVICES_CACHE' => $laravel.'/bootstrap/cache/services.php',
            'APP_PACKAGES_CACHE' => $laravel.'/bootstrap/cache/packages.php',
            'APP_CONFIG_CACHE' => $laravel.'/bootstrap/cache/config.php',
            'APP_ROUTES_CACHE' => $laravel.'/bootstrap/cache/routes-v7.php',
            'APP_EVENTS_CACHE' => $laravel.'/bootstrap/cache/events.php',
        ];
    }

    /**
     * Deletes the throwaway Laravel folder of a Pest run. A folder Molly cannot delete stays where it is.
     */
    private static function deleteLaravel(string $laravel): void
    {
        try {
            if (is_link($laravel)) {
                File::delete($laravel);
            } else {
                File::deleteDirectory($laravel);
            }
        } catch (Throwable) {
        }
    }

    /**
     * Deletes the throwaway Laravel folders left in an evidence directory by Pest runs whose process was killed before
     * its own cleanup ran, without following a link. A folder Molly cannot delete stays where it is.
     */
    public static function discardLaravelFolders(string $evidenceDirectory): void
    {
        $pestDirectories = glob(rtrim($evidenceDirectory, '/').'/pest-*');
        if ($pestDirectories === false) {
            return;
        }
        foreach ($pestDirectories as $path) {
            if (! is_dir($path) || is_link($path)) {
                continue;
            }
            self::deleteLaravel($path.'/laravel');
        }
    }

    /** @return array<string, false> */
    private function workspaceEnvironment(): array
    {
        $path = app()->environmentFilePath();
        if (! is_file($path)) {
            return [];
        }

        return array_fill_keys(array_keys(Dotenv::parse(file_get_contents($path))), false);
    }

    /**
     * @return array{reason: string}|array{tests: int, assertions: int, failures: int, errors: int, skipped: int, identified_required_test: bool, failing_tests: list<array<string, string>>}
     */
    private function readEvidence(string $path, string $workspace, string $testPath): array
    {
        clearstatcache(true, $path);
        if (is_link($path)) {
            return ['reason' => 'junit_invalid'];
        }
        if (! is_file($path) || ! is_readable($path)) {
            return ['reason' => 'junit_missing'];
        }

        $xml = file_get_contents($path);
        $document = new DOMDocument;
        $previous = libxml_use_internal_errors(true);

        try {
            $loaded = $xml !== false && $xml !== '' && $document->loadXML($xml, LIBXML_NONET);
        } finally {
            libxml_clear_errors();
            libxml_use_internal_errors($previous);
        }

        if (! $loaded || $document->doctype !== null || ! in_array($document->documentElement?->tagName, ['testsuites', 'testsuite'], true)) {
            return ['reason' => 'junit_invalid'];
        }

        $xpath = new DOMXPath($document);
        $counts = $this->testCounts($xpath);

        if ($counts === null || ! $this->suiteCountsMatch($xpath, $counts)) {
            return ['reason' => 'junit_invalid'];
        }

        return [
            ...$counts,
            'identified_required_test' => $this->identifiesRequiredTest($xpath, $workspace, $testPath),
            'failing_tests' => $this->failingTests($xpath),
        ];
    }

    /**
     * Failing and erroring test cases from JUnit, bounded to 50 entries.
     * The message is diagnostic text only; identity comes from name, file, kind, and type.
     *
     * @return list<array{name: string, file: string, kind: string, type: string, message: string}>
     */
    private function failingTests(DOMXPath $xpath): array
    {
        $failing = [];
        foreach ($xpath->query('//testcase[failure or error]') as $test) {
            foreach ($xpath->query('failure | error', $test) as $problem) {
                $failing[] = [
                    'name' => $test->getAttribute('name'),
                    'file' => explode('::', str_replace('\\', '/', $test->getAttribute('file')), 2)[0],
                    'kind' => $problem->nodeName,
                    'type' => $problem->getAttribute('type'),
                    'message' => mb_strcut(trim($problem->getAttribute('message') ?: $problem->textContent), 0, 512, 'UTF-8'),
                ];
                if (count($failing) === 50) {
                    return $failing;
                }
            }
        }

        return $failing;
    }

    private function identifiesRequiredTest(DOMXPath $xpath, string $workspace, string $testPath): bool
    {
        $required = str_replace('\\', '/', $testPath);
        $workspace = rtrim(str_replace('\\', '/', $workspace), '/');
        $absolute = $workspace.'/'.ltrim($required, '/');
        $directory = is_dir($absolute);
        $names = $this->expectedTestNames($required);

        foreach ($xpath->query('//testcase | //testsuite') as $node) {
            $file = str_replace('\\', '/', $node->getAttribute('file'));
            $class = str_replace('\\', '/', str_replace('.', '/', $node->getAttribute('class') !== '' ? $node->getAttribute('class') : $node->getAttribute('classname')));
            if ($this->matchesRequiredPath($file, $required, $absolute, $directory, $names)
                || $this->matchesRequiredClass($class, $names, $directory)) {
                return true;
            }
        }

        return false;
    }

    /** @return list<string> */
    private function expectedTestNames(string $required): array
    {
        $base = preg_replace('/\.php$/i', '', basename($required)) ?? basename($required);
        $names = [$base];
        if (str_ends_with($base, 'Test') && strlen($base) > 4) {
            $names[] = substr($base, 0, -4);
        }

        return $names;
    }

    /** @param  list<string>  $names */
    private function matchesRequiredPath(string $file, string $required, string $absolute, bool $directory, array $names): bool
    {
        if ($file === '') {
            return false;
        }

        $path = explode('::', $file, 2)[0];
        if ($path === $required || $path === $absolute || str_ends_with($path, '/'.$required)) {
            return true;
        }
        if ($directory && (str_starts_with($path, $absolute.'/') || str_starts_with($path, rtrim($required, '/').'/'))) {
            return true;
        }

        return ! str_contains($path, '/') && ($directory || in_array($path, $names, true));
    }

    /** @param  list<string>  $names */
    private function matchesRequiredClass(string $class, array $names, bool $directory): bool
    {
        if ($class === '') {
            return false;
        }

        return $directory || in_array(basename($class), $names, true);
    }

    /**
     * @return array{tests: int, assertions: int, failures: int, errors: int, skipped: int}|null
     */
    private function testCounts(DOMXPath $xpath, ?DOMNode $context = null): ?array
    {
        $counts = ['tests' => 0, 'assertions' => 0, 'failures' => 0, 'errors' => 0, 'skipped' => 0];

        foreach ($xpath->query('.//testcase', $context) as $test) {
            $assertions = $test->getAttribute('assertions');

            if (! ctype_digit($assertions)) {
                return null;
            }

            $counts['tests']++;
            $counts['assertions'] += (int) $assertions;
            $counts['failures'] += (int) $xpath->evaluate('count(failure)', $test);
            $counts['errors'] += (int) $xpath->evaluate('count(error)', $test);
            $counts['skipped'] += (int) $xpath->evaluate('count(skipped)', $test);
        }

        return $counts;
    }

    /**
     * @param  array{tests: int, assertions: int, failures: int, errors: int, skipped: int}  $counts
     */
    private function suiteCountsMatch(DOMXPath $xpath, array $counts): bool
    {
        foreach ($xpath->query('//testsuite | /testsuites') as $suite) {
            $descendants = $this->testCounts($xpath, $suite);
            if ($descendants === null) {
                return false;
            }
            foreach ($descendants as $key => $count) {
                if (! $suite->hasAttribute($key) && ($key !== 'tests' || $suite->nodeName === 'testsuites')) {
                    continue;
                }
                if (! ctype_digit($suite->getAttribute($key)) || (int) $suite->getAttribute($key) !== $count) {
                    return false;
                }
            }
        }
        $declaredTests = 0;
        foreach ($xpath->query('/testsuite | /testsuites/testsuite') as $suite) {
            $declaredTests += (int) $suite->getAttribute('tests');
        }

        return $declaredTests === $counts['tests'];
    }
}
