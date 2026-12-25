<?php

use Composer\InstalledVersions;
use Illuminate\Support\Facades\File;
use PHPUnit\Framework\Assert;
use Sifrious\Molly\Actions\InspectSeamRun;
use Sifrious\Molly\Models\SeamRevision;
use Sifrious\Molly\Seams\PackFiles;

require_once __DIR__.'/LaravelApplicationFixture.php';

/** The readiness controller contract from the bundled pack's conformance file, the one source every variant runs. */
function seamHttpContract(): array
{
    return seamConformance('controllers')['contract'];
}

function seamApplicationFixture(): string
{
    $workspace = laravelShapedWorkspace();
    writeLaravelApplicationFiles($workspace);
    File::put($workspace.'/.gitignore', "/.molly/\n/.phpunit.cache/\n/.phpunit.result.cache\n/storage/\n");
    File::put($workspace.'/composer.lock', json_encode(['packages' => [['name' => 'laravel/framework', 'version' => 'v13.0.0']]]));
    File::put($workspace.'/artisan', '<?php // Test fixture entry point.');
    commitGitWorkspace($workspace, 'Prepare seam fixture');

    return $workspace;
}

/** The readiness command contract from the bundled pack's conformance file. */
function seamConsoleContract(): array
{
    return seamConformance('commands')['contract'];
}

function prepareSeamConsoleFixture(string $workspace): void
{
    File::ensureDirectoryExists($workspace.'/app/Console');
    File::put($workspace.'/app/Console/ReadyCommand.php', "<?php\nnamespace App\\Console;\nclass ReadyCommand extends \\Illuminate\\Console\\Command { protected \$signature = 'readiness:check'; public function handle() { \$this->line('Not ready'); return 1; } }\n");
    File::put($workspace.'/tests/SeamServiceProvider.php', "<?php\nnamespace Tests;\nclass SeamServiceProvider extends \\Illuminate\\Support\\ServiceProvider { public function boot() { \$this->commands([\\App\\Console\\ReadyCommand::class]); } }\n");
    $case = File::get($workspace.'/tests/TestCase.php');
    $case = str_replace('protected function defineEnvironment', 'protected function getPackageProviders($app): array { return [SeamServiceProvider::class]; }'."\n\n    ".'protected function defineEnvironment', $case);
    File::put($workspace.'/tests/TestCase.php', $case);
    commitGitWorkspace($workspace, 'Register the baseline command');
}

const SEAM_CONFORMANCE_UPDATE_FLAG = 'MOLLY_UPDATE_SEAM_CONFORMANCE';

/**
 * The assertion each test-level invariant needs in the generated protected test. An invariant is claimed only when its
 * assertion is in the test the person locks; separate-process has none, because Artisan runs in the test process.
 */
const SEAM_CONFORMANCE_TEST_ASSERTIONS = [
    'registered-route' => '$this->json(', 'exact-status' => '->assertStatus(', 'exact-json' => '->assertExactJson(',
    'json-content-type' => "->assertHeader('Content-Type'", 'registered-command' => '$this->artisan(', 'exact-exit' => '->assertExitCode(',
    'output-line' => '->expectsOutput(',
];

/** The invariants a PHP run shows through its recorded PRE and sensitivity results rather than through an assertion. */
const SEAM_CONFORMANCE_STEP_INVARIANTS = ['baseline-assertion-failure', 'targeted-sensitivity'];

/** Declared invariants that no PHP test asserts yet, each with the reason. A declared invariant must be on one of the three lists. */
const SEAM_CONFORMANCE_UNASSERTED_INVARIANTS = [
    'separate-process' => 'Artisan runs the command in the test process; the generated test never starts php artisan.',
];

/** The PHP variant the full-plan tests prove, named for the installed laravel/framework major, so a lock move cannot file a result under another major. */
function seamConformancePhpVariant(): string
{
    return 'php:laravel-'.explode('.', ltrim(InstalledVersions::getPrettyVersion('laravel/framework'), 'v'))[0].':pest';
}

/** The PHP minor version this process runs, as records name it. */
function seamConformancePhpMinor(): string
{
    return PHP_MAJOR_VERSION.'.'.PHP_MINOR_VERSION;
}

/**
 * The executed PHP record checked in to a pack's conformance file, whichever lane recorded it. A file holds at most
 * one; SeamCoverageTest checks that.
 */
function seamConformanceRecordedPhp(string $seam, ?string $path = null): ?array
{
    $file = json_decode(File::get($path ?? seamConformancePath($seam)), true, flags: JSON_THROW_ON_ERROR);

    return array_values(array_filter($file['variants'], fn (mixed $variant): bool => is_array($variant) && ($variant['language'] ?? null) === 'php'
        && in_array($variant['status'] ?? null, ['PASS', 'FAIL'], true)))[0] ?? null;
}

/** Whether this process runs the lane, the Laravel major and PHP minor, that the checked-in record names. */
function seamConformanceOnRecordedLane(?array $recorded): bool
{
    return $recorded !== null && $recorded['id'] === seamConformancePhpVariant() && $recorded['revision']['php'] === seamConformancePhpMinor();
}

/**
 * A PHP record without what names or depends on its lane: the ID, the package versions, the PHP minor, and each
 * failing assertion's message, which the installed Laravel and PHPUnit word.
 */
function seamConformanceLaneFree(array $record): array
{
    unset($record['id'], $record['revision']['packages'], $record['revision']['php']);
    $record['steps'] = array_map(fn (array $step): array => [...$step, 'processes' => array_map(fn (array $process): array => [...$process,
        'failed' => array_map(fn (array $failed): array => array_diff_key($failed, ['message' => true]), $process['failed'])], $step['processes'])],
        $record['steps'] ?? []);

    return $record;
}

function seamConformancePath(string $seam): string
{
    return dirname(__DIR__, 2).'/resources/seams/packs/laravel-framework/'.$seam.'/conformance.json';
}

/** A bundled pack's conformance file: the shared contract, the invariants and one record per language variant. */
function seamConformance(string $seam): array
{
    return json_decode(File::get(seamConformancePath($seam)), true, flags: JSON_THROW_ON_ERROR);
}

/**
 * The conformance invariants a PHP run proves, in the file's order: each test-level invariant whose assertion the
 * generated test makes, baseline-assertion-failure when PRE failed only by assertion on missing behavior, and
 * targeted-sensitivity when the mutated copy failed the negative control's case by assertion.
 *
 * @param  list<array>  $steps  The record's steps, as seamConformanceRecord() builds them.
 * @return list<string>
 */
function seamConformanceInvariants(array $file, string $test, array $steps): array
{
    $passed = fn (string $id): ?array => array_values(array_filter($steps, fn (array $step): bool => $step['step'] === $id && $step['state'] === 'PASS'))[0] ?? null;
    $assertionFailure = fn (array $process, ?string $case = null): bool => $process['exit_code'] === 1 && $process['failed'] !== []
        && array_filter($process['failed'], fn (array $failed): bool => $failed['kind'] !== 'failure') === []
        && ($case === null || array_filter($process['failed'], fn (array $failed): bool => str_contains($failed['test'], 'seam '.$case.':')) !== []);
    $pre = $passed('pre');
    $sensitivity = $passed('sensitivity');
    $shown = [...array_map(fn (string $assertion): bool => str_contains($test, $assertion), SEAM_CONFORMANCE_TEST_ASSERTIONS),
        ...array_combine(SEAM_CONFORMANCE_STEP_INVARIANTS, [
            $pre !== null && $pre['classification'] === 'missing_behavior' && $assertionFailure($pre['processes'][0]),
            $sensitivity !== null && array_filter($sensitivity['processes'],
                fn (array $process): bool => $assertionFailure($process, $file['contract']['negative_control']['case_id'])) !== [],
        ])];

    return array_values(array_filter(array_column($file['invariants'], 'id'), fn (string $id): bool => $shown[$id] ?? false));
}

/**
 * The PHP variant record a finished revision proves. It keeps each step's state, error code, RED classification and,
 * for every process the step started, the command, exit code and failing tests, and derives the invariants from the
 * generated test and those steps. Paths, timings, JUnit files, Pest directories and attempt IDs are left out or replaced by
 * placeholders, and PHP is recorded to its minor version, so the same contract, pack, installed packages and PHP
 * minor always produce the same record.
 */
function seamConformanceRecord(SeamRevision $revision, string $limitation): array
{
    $report = app(InspectSeamRun::class)->handle($revision->id);
    $workspace = rtrim($revision->snapshot['workspace'], '/').'/';
    $command = fn (array $argv): string => implode(' ', array_map(function (string $argument, int $position) use ($argv, $workspace): string {
        if ($argument === PHP_BINARY) {
            return 'php';
        }
        if (($argv[$position - 1] ?? null) === '--log-junit') {
            return '{junit}';
        }
        if (($argv[$position - 1] ?? null) === '--cache-directory') {
            return '{pest}';
        }
        $argument = str_starts_with($argument, $workspace) ? substr($argument, strlen($workspace)) : $argument;
        $argument = preg_replace('~\A.*/molly-seam-control-[0-9a-f]+/~', '', $argument);

        return preg_replace('~MollyBaseline[0-9a-f]+Test~', 'MollyBaseline{attempt}Test', $argument);
    }, $argv, array_keys($argv)));
    $process = fn (array $observed): array => ['command' => $command($observed['command']), 'exit_code' => $observed['exit_code'] ?? null,
        // JUnit prefixes the failure message with the test name; the first line after it says why the assertion failed.
        'failed' => array_map(fn (array $test): array => ['test' => $test['name'], 'kind' => $test['kind'],
            'message' => strtok(str_starts_with($test['message'], $test['name']) ? substr($test['message'], strlen($test['name'])) : $test['message'], "\n")],
            $observed['failing_tests'] ?? [])];
    $steps = [];
    foreach ($report['attempts'] as $attempt) {
        $result = $attempt['report']['step_result'];
        $observed = $result['observed'];
        // Harness reports its one process at the top level. PRE, POST and sensitivity nest theirs in the order they ran.
        $processes = isset($observed['command']) ? [$observed]
            : array_values(array_filter([$observed['clean_copy'] ?? null, $observed['verification'] ?? null, $observed['baseline_probe'] ?? null]));
        $steps[] = ['step' => $attempt['report']['seam']['step_id'], 'state' => $result['state'], 'error' => $result['error']['code'] ?? null,
            'classification' => $observed['classification']['classification'] ?? null, 'processes' => array_map($process, $processes)];
    }
    $post = $report['results']['post']['observed']['verification'];
    $file = seamConformance(basename($revision->seam_id));

    return ['id' => seamConformancePhpVariant(), 'language' => 'php', 'framework' => 'laravel/framework', 'status' => $report['completed'] ? 'PASS' : 'FAIL',
        'revision' => ['pack' => $revision->seam_id, 'pack_version' => $revision->snapshot['pack']['manifest']['pack_version'],
            'pack_sha256' => $revision->snapshot['pack']['digest'], 'contract_sha256' => $revision->snapshot['preview']['contract_digest'],
            // The invariant statements the run was judged against, so rewording one marks the record stale.
            'invariants_sha256' => hash('sha256', app(PackFiles::class)->canonical($file['invariants'])),
            'packages' => array_combine($names = ['laravel/framework', 'orchestra/testbench', 'pestphp/pest', 'phpunit/phpunit'],
                array_map(fn (string $name): ?string => InstalledVersions::getPrettyVersion($name), $names)),
            // Minor, not patch: a PHP security release changes no seam behavior, and the record would otherwise change with every one.
            'php' => seamConformancePhpMinor()],
        'command' => $command($post['command']), 'exit_code' => $post['exit_code'], 'artifact_sha256' => $revision->snapshot['preview']['sha256'],
        'invariants' => seamConformanceInvariants($file, $revision->snapshot['preview']['contents'], $steps), 'steps' => $steps, 'blocker' => null, 'limitation' => $limitation];
}

/**
 * Compare a fresh PHP record with the one checked in to the pack's conformance file, or replace the checked-in record
 * in an update run. An update run fails the test after writing, so a rewrite never counts as a pass. With
 * MOLLY_UPDATE_SEAM_CONFORMANCE=1 it writes only on the recorded lane; moving the recorded lane to this run's Laravel
 * major and PHP minor needs MOLLY_UPDATE_SEAM_CONFORMANCE=move-lane. On the recorded lane the whole record must match.
 * On another lane, which composer.json also allows, only the lane-free fields must match. $path points the comparison
 * at another copy of the file, as the update-mode tests do.
 */
function assertSeamConformanceRecord(string $seam, array $record, ?string $path = null): void
{
    $path ??= seamConformancePath($seam);
    $relative = 'resources/seams/packs/laravel-framework/'.$seam.'/conformance.json';
    $here = seamConformancePhpVariant().' on PHP '.seamConformancePhpMinor();
    $mode = getenv(SEAM_CONFORMANCE_UPDATE_FLAG);
    if ($mode === '1' || $mode === 'move-lane') {
        // Decode objects as objects, so empty JSON objects in the shared contract stay objects when the file is written back.
        $file = json_decode(File::get($path), flags: JSON_THROW_ON_ERROR);
        $variants = is_object($file) && is_array($file->variants ?? null) ? $file->variants : null;
        if ($variants === null || array_filter($variants, fn (mixed $variant): bool => ! is_object($variant) || ! is_string($variant->id ?? null)
            || ! is_string($variant->language ?? null) || ! is_string($variant->status ?? null)) !== []) {
            Assert::fail("Wrote nothing: {$relative} needs a variants list whose every entry has a string id, language and status. Fix the file, then run the update again.");
        }
        $lane = seamConformanceRecordedPhp($seam, $path);
        if ($mode === '1' && $lane !== null && ! seamConformanceOnRecordedLane($lane)) {
            Assert::fail("Wrote nothing: this run is {$here}, but {$relative} records {$lane['id']} on PHP {$lane['revision']['php']}. Run the update on the recorded lane, "
                .'or set '.SEAM_CONFORMANCE_UPDATE_FLAG."=move-lane to make {$here} the recorded lane.");
        }
        // The new record replaces the one with its ID and the executed PHP record of the lane it moves from, so the file keeps one.
        $file->variants = [json_decode(json_encode($record, JSON_THROW_ON_ERROR), flags: JSON_THROW_ON_ERROR), ...array_values(array_filter($variants,
            fn (object $variant): bool => $variant->id !== $record['id'] && ! ($variant->language === 'php' && in_array($variant->status, ['PASS', 'FAIL'], true))))];
        File::put($path, json_encode($file, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n");
        Assert::fail("Wrote the {$record['id']} record in {$relative}. Review git diff resources/seams/packs, then run tests/Feature/SeamExecutionTest.php again without "
            .SEAM_CONFORMANCE_UPDATE_FLAG.'. An update run always fails.');
    }
    $lane = seamConformanceRecordedPhp($seam, $path);
    if (! seamConformanceOnRecordedLane($lane)) {
        Assert::assertSame(seamConformanceLaneFree($lane ?? []), seamConformanceLaneFree($record), "This run is {$here}, "
            .'but '.$relative.' records '.($lane === null ? 'no executed PHP run' : "{$lane['id']} on PHP {$lane['revision']['php']}")
            .'. On another lane only the lane-free fields are compared, and they no longer match this run.');

        return;
    }
    $recorded = array_values(array_filter(json_decode(File::get($path), true, flags: JSON_THROW_ON_ERROR)['variants'],
        fn (array $variant): bool => $variant['id'] === $record['id']));
    $update = SEAM_CONFORMANCE_UPDATE_FLAG.'=1 vendor/bin/pest tests/Feature/SeamExecutionTest.php';
    $message = "The {$record['id']} record in {$relative} no longer matches this run. If the change is intended, run {$update} and review the diff.";
    $withoutPackages = function (array $record): array {
        unset($record['revision']['packages']);

        return $record;
    };
    if (count($recorded) === 1 && $recorded[0] !== $record && $withoutPackages($recorded[0]) === $withoutPackages($record)) {
        [$before, $after] = [$recorded[0]['revision']['packages'], $record['revision']['packages']];
        $changed = array_filter(array_unique([...array_keys($before), ...array_keys($after)]), fn (string $name): bool => ($before[$name] ?? null) !== ($after[$name] ?? null));
        $message = "Only package versions differ in the {$record['id']} record in {$relative}: "
            .implode(', ', array_map(fn (string $name): string => $name.' '.($before[$name] ?? 'none').' -> '.($after[$name] ?? 'none'), $changed))
            .". Review the lock change, then run {$update} and review the diff.";
    }
    Assert::assertSame([$record], $recorded, $message);
}
