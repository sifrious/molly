<?php

use Sifrious\Molly\Actions\CheckEnvironment;
use Sifrious\Molly\Complexity\Support\LineClassifier;
use Sifrious\Molly\Native\RustCore;

/*
 * The PHP side of the molly-core/1 contract (MME-9506). Fake binaries are small shell scripts, so
 * the fallback paths run everywhere. The real binary test runs when `cargo build` has produced
 * target/debug/molly-core and is skipped, with that reason, when it has not.
 */

const FAKE_DIGEST = 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa';

function fakeCapabilities(string $contract = 'molly-core/1', array $ids = ['clever.line-count']): string
{
    return json_encode([
        'contract' => $contract,
        'core_version' => '9.9.9',
        'capabilities' => array_map(fn (string $id): array => ['id' => $id, 'corpus' => 'resources/parity/x.json', 'corpus_sha256' => FAKE_DIGEST], $ids),
    ], JSON_THROW_ON_ERROR);
}

function fakeResult(array $overrides = []): string
{
    return json_encode(array_merge([
        'contract' => 'molly-core/1',
        'core_version' => '9.9.9',
        'capability' => 'clever.line-count',
        'status' => 'ok',
        'output' => ['code' => 7, 'comment' => 7, 'blank' => 7],
        'error' => null,
    ], $overrides), JSON_THROW_ON_ERROR);
}

/** Write an executable that prints $capabilities for `capabilities` and runs $call for `call`; stdin of `call` goes to $record. */
function fakeCore(string $capabilities, string $call, int $capabilitiesExit = 0, string $record = '/dev/null'): string
{
    $dir = sys_get_temp_dir().'/molly-core-fake-'.bin2hex(random_bytes(6));
    mkdir($dir);
    $path = $dir.'/molly-core';
    file_put_contents($path, "#!/bin/sh\ncase \"\$1\" in\n  capabilities)\n    cat <<'JSON'\n{$capabilities}\nJSON\n    exit {$capabilitiesExit} ;;\n  call)\n    cat > {$record}\n    {$call}\n    ;;\nesac\n");
    chmod($path, 0755);

    return $path;
}

/** A shell command that prints $stdout exactly. */
function prints(string $stdout): string
{
    return "cat <<'JSON'\n{$stdout}\nJSON";
}

function useCore(?string $binary, int $timeout = 10): void
{
    config()->set('molly.rust_core.binary', $binary);
    config()->set('molly.rust_core.timeout', $timeout);
    app()->forgetInstance(RustCore::class);
}

function phpCounts(string $contents, string $profile): array
{
    return (new LineClassifier)->count($contents, $profile);
}

it('keeps every count in PHP while the Rust core is off', function () {
    useCore(null);
    $result = app(LineClassifier::class)->countWithEngine("<?php\n// c\n\n", 'php');

    expect($result)->toBe(['counts' => ['code' => 1, 'comment' => 1, 'blank' => 1], 'engine' => 'php', 'fallback' => null])
        ->and(config('molly.rust_core.binary'))->toBeNull();
});

it('falls back to PHP with a reason when the binary is missing', function () {
    useCore('/nonexistent/molly-core');
    $result = app(LineClassifier::class)->countWithEngine("a();\n// c\n", 'php');

    expect($result['engine'])->toBe('php')
        ->and($result['counts'])->toBe(phpCounts("a();\n// c\n", 'php'))
        ->and($result['fallback']['reason'])->toBe('rust_core_binary_missing');
});

it('uses the Rust answer when the binary is healthy', function () {
    useCore(fakeCore(fakeCapabilities(), prints(fakeResult())));
    $result = app(LineClassifier::class)->countWithEngine("a();\n", 'php');

    expect($result)->toBe(['counts' => ['code' => 7, 'comment' => 7, 'blank' => 7], 'engine' => 'rust', 'fallback' => null]);
});

it('sends the contract envelope on stdin', function () {
    $record = sys_get_temp_dir().'/molly-core-request-'.bin2hex(random_bytes(6)).'.json';
    useCore(fakeCore(fakeCapabilities(), prints(fakeResult()), record: $record));

    app(LineClassifier::class)->countWithEngine("x\xFF\n", 'php');
    $request = json_decode((string) file_get_contents($record), true);

    expect($request['contract'])->toBe('molly-core/1')
        ->and($request['capability'])->toBe('clever.line-count')
        ->and($request['input']['profile'])->toBe('php')
        ->and(base64_decode($request['input']['contents_base64'], true))->toBe("x\xFF\n");
});

it('treats a binary that cannot list capabilities as too old', function () {
    useCore(fakeCore('not json', 'exit 0', 2));
    $result = app(LineClassifier::class)->countWithEngine("a();\n", 'php');

    expect($result['engine'])->toBe('php')->and($result['fallback']['reason'])->toBe('rust_core_too_old');
});

it('treats another contract version as too old', function () {
    useCore(fakeCore(fakeCapabilities('molly-core/2'), 'exit 0'));

    expect(app(LineClassifier::class)->countWithEngine("a();\n", 'php')['fallback']['reason'])->toBe('rust_core_too_old');
});

it('treats a missing capability as too old', function () {
    useCore(fakeCore(fakeCapabilities(ids: []), 'exit 0'));

    expect(app(LineClassifier::class)->countWithEngine("a();\n", 'php')['fallback']['reason'])->toBe('rust_core_too_old');
});

it('refuses malformed output instead of reading it as a count', function (string $stdout) {
    useCore(fakeCore(fakeCapabilities(), prints($stdout)));
    $result = app(LineClassifier::class)->countWithEngine("a();\n// c\n", 'php');

    expect($result['engine'])->toBe('php')
        ->and($result['fallback']['reason'])->toBe('rust_core_malformed')
        ->and($result['counts'])->toBe(phpCounts("a();\n// c\n", 'php'));
})->with([
    'not json' => ['garbage'],
    'extra key' => [fn () => fakeResult(['output' => ['code' => 1, 'comment' => 1, 'blank' => 1, 'score' => 9]])],
    'negative count' => [fn () => fakeResult(['output' => ['code' => -1, 'comment' => 1, 'blank' => 1]])],
    'string count' => [fn () => fakeResult(['output' => ['code' => '1', 'comment' => 1, 'blank' => 1]])],
    'missing count' => [fn () => fakeResult(['output' => ['code' => 1, 'comment' => 1]])],
    'other capability' => [fn () => fakeResult(['capability' => 'tarpit.f'])],
    'wrong contract' => [fn () => fakeResult(['contract' => 'molly-core/2'])],
]);

it('refuses a result with status error even when the exit code is 0', function () {
    $stdout = fakeResult(['status' => 'error', 'output' => null, 'error' => ['code' => 'input_invalid', 'message' => 'bad']]);
    useCore(fakeCore(fakeCapabilities(), prints($stdout)));
    $result = app(LineClassifier::class)->countWithEngine("a();\n", 'php');

    expect($result['engine'])->toBe('php')->and($result['fallback']['reason'])->toBe('rust_core_failed');
});

it('falls back when the binary exits non-zero', function () {
    $stdout = fakeResult(['status' => 'error', 'output' => null, 'error' => ['code' => 'input_invalid', 'message' => 'bad input']]);
    useCore(fakeCore(fakeCapabilities(), prints($stdout)."\nexit 1"));
    $result = app(LineClassifier::class)->countWithEngine("a();\n", 'php');

    expect($result['fallback']['reason'])->toBe('rust_core_failed')
        ->and($result['fallback']['message'])->toContain('input_invalid: bad input');
});

it('falls back when the binary is too slow', function () {
    useCore(fakeCore(fakeCapabilities(), 'sleep 5'), timeout: 1);
    $result = app(LineClassifier::class)->countWithEngine("a();\n", 'php');

    expect($result['engine'])->toBe('php')->and($result['fallback']['reason'])->toBe('rust_core_timeout');
});

it('reports the Rust core in doctor without making it a readiness failure', function () {
    useCore(null);
    $off = array_column(app(CheckEnvironment::class)->handle(__DIR__.'/../..')['checks'], null, 'name')['Rust core'];

    useCore('/nonexistent/molly-core');
    $missing = array_column(app(CheckEnvironment::class)->handle(__DIR__.'/../..')['checks'], null, 'name')['Rust core'];

    useCore(fakeCore(fakeCapabilities(), 'exit 0'));
    $ready = array_column(app(CheckEnvironment::class)->handle(__DIR__.'/../..')['checks'], null, 'name')['Rust core'];

    expect([$off['status'], $off['code']])->toBe(['passed', 'rust_core_disabled'])
        ->and([$missing['status'], $missing['code']])->toBe(['unknown', 'rust_core_binary_missing'])
        ->and($missing['message'])->toContain('PHP implementation')
        ->and([$ready['status'], $ready['code']])->toBe(['passed', 'rust_core_ready'])
        ->and($ready['message'])->toContain('9.9.9');
});

it('matches PHP on every parity case through the real molly-core binary', function () {
    $binary = dirname(__DIR__, 2).'/target/debug/molly-core';
    if (! is_executable($binary)) {
        $this->markTestSkipped('Not run: build the binary first with `cargo build`, then rerun.');
    }

    useCore($binary);
    $dir = dirname(__DIR__, 2).'/resources/parity/line-classifier';
    $manifest = json_decode((string) file_get_contents($dir.'/expected.json'), true, flags: JSON_THROW_ON_ERROR);
    $classifier = app(LineClassifier::class);

    expect(app(RustCore::class)->status()['state'])->toBe('ready');

    foreach ($manifest['cases'] as $case) {
        $result = $classifier->countWithEngine((string) file_get_contents($dir.'/'.$case['file']), $case['profile']);

        expect($result['engine'])->toBe('rust', $case['file'])
            ->and($result['fallback'])->toBeNull()
            ->and($result['counts'])->toBe($case['expected'], $case['file']);
    }
});
