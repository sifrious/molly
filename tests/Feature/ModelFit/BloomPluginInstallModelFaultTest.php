<?php

/*
 * M13.16, Bloom plugin interface: model installation with fault injection.
 * Covers the three M13.16 fault scenarios (corrupt digest, interrupted download,
 * concurrent install) through the same real molly:install-model command that
 * the Bloom plugin invokes. Completes the mandatory two-interface coverage.
 */

use Illuminate\Http\Client\Factory as HttpFactory;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Agents\ReadinessCheck;
use Sifrious\Molly\Agents\TarpitReviewer;
use Sifrious\Molly\ModelFit\ModelRecords;
use Sifrious\Molly\Settings\SettingsStore;

beforeEach(function () {
    $this->home = sys_get_temp_dir().'/molly-bloom-fault-home-'.bin2hex(random_bytes(6));
    app()->instance(SettingsStore::class, new SettingsStore($this->home));
    config(['molly.agent' => 'ollama', 'molly.model' => 'local-test-model']);
});

afterEach(function () {
    File::deleteDirectory($this->home);
});

function bloomFaultInstallHost(string $fixture): array
{
    return replayHardwareFixture($fixture, [
        'vm_stat' => commandOutput("Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free: 6000000.\nPages active: 1000.\nPages inactive: 0.\nPages speculative: 0.\nPages wired down: 1000.\nPages purgeable: 0.\nPages occupied by compressor: 0.\n"),
    ], fakeHttp: false);
}

function bloomFaultFakeOllamaApi(array $pullBehaviors = [], array $installed = []): object
{
    $known = [
        'gpt-oss:20b' => [GPT_OSS_20B_DIGEST, 13793441244],
        'gpt-oss:120b' => [GPT_OSS_120B_DIGEST, 65369818941],
        'gpt-oss:120b-code' => [GPT_OSS_120B_CODE_DIGEST, 65369818623],
    ];
    $entry = fn (string $name, ?string $digest = null): array => [
        'name' => $name, 'model' => $name,
        'digest' => $digest ?? $known[$name][0],
        'size' => $known[$name][1],
    ];
    $state = (object) ['models' => [], 'version' => '0.34.4', 'pull' => $pullBehaviors, 'pulls' => [], 'onPull' => null];
    foreach ($installed as $name) {
        $state->models[$name] = $entry($name);
    }
    $stream = fn (array $lines) => Http::response(implode("\n", array_map(fn (array $line): string => json_encode($line), $lines))."\n");

    Http::swap(new HttpFactory(app('events')));
    Http::preventStrayRequests();
    Http::fake([
        'localhost:11434/api/version' => fn () => Http::response(['version' => $state->version]),
        'localhost:11434/api/tags' => fn () => Http::response(['models' => array_values($state->models)]),
        'localhost:11434/api/ps' => fn () => Http::response(['models' => []]),
        'localhost:11434/api/pull' => function (Request $request) use ($state, $entry, $stream, $known) {
            $name = $request['model'];
            $state->pulls[] = $name;
            if ($state->onPull !== null) {
                ($state->onPull)($name);
            }
            $size = $known[$name][1];
            $started = [
                ['status' => 'pulling manifest'],
                ['status' => 'pulling weights', 'digest' => 'sha256:weights', 'total' => $size, 'completed' => intdiv($size, 2)],
            ];
            $finished = [
                ['status' => 'pulling weights', 'digest' => 'sha256:weights', 'total' => $size, 'completed' => $size],
                ['status' => 'verifying sha256 digest'],
                ['status' => 'writing manifest'],
                ['status' => 'success'],
            ];
            $behavior = $state->pull[$name] ?? 'success';

            return match (true) {
                $behavior === 'success' => (function () use ($state, $entry, $name, $stream, $started, $finished) {
                    $state->models[$name] = $entry($name);

                    return $stream([...$started, ...$finished]);
                })(),
                $behavior === 'wrong-digest' => (function () use ($state, $entry, $name, $stream, $started, $finished) {
                    $state->models[$name] = $entry($name, str_repeat('e', 64));

                    return $stream([...$started, ...$finished]);
                })(),
                $behavior === 'interrupt' => $stream($started),
                $behavior === 'refused' => Http::failedConnection(),
                default => $stream([...$started, ['error' => substr($behavior, 6)]]),
            };
        },
        'localhost:11434/api/create' => function (Request $request) use ($state, $entry) {
            $state->models[$request['model']] = $entry($request['model']);

            return Http::response(['status' => 'success']);
        },
    ]);

    return $state;
}

function bloomReadyModel(): void
{
    ReadinessCheck::fake([['answer' => 42]]);
    ChangeWriter::fake([['summary' => 'Add Cart::total().', 'files' => [['path' => 'app/Cart.php', 'content' => "<?php\n\nnamespace App;\n\nclass Cart\n{\n    public function __construct(private array \$lines) {}\n\n    public function total(): int\n    {\n        return array_sum(array_column(\$this->lines, 'price'));\n    }\n}\n"]]]]);
    TarpitReviewer::fake([['checks' => array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'Nothing to report.']), 'findings' => []]]);
}

it('Bloom plugin interface: rejects a corrupt model when the downloaded digest does not match', function () {
    $fixture = bloomFaultInstallHost('m2-pro-16gb-external');
    bloomFaultFakeOllamaApi(['gpt-oss:20b' => 'error:digest mismatch, file must be downloaded again: expected sha256:e7b273f9, got sha256:0000']);

    [$exit, $result] = mollyJson('molly:install-model', ['--destination' => $fixture['destination'], '--approve' => true]);

    expect($exit)->toBe(1)
        ->and($result['status'])->toBe('failed')
        ->and($result['code'])->toBe('DIGEST_MISMATCH')
        ->and(app(ModelRecords::class)->journal('gpt-oss:20b')['state'])->toBe('failed');
});

it('Bloom plugin interface: resumes a partial model download on the next invocation', function () {
    $fixture = bloomFaultInstallHost('m2-pro-16gb-external');
    $state = bloomFaultFakeOllamaApi(['gpt-oss:20b' => 'interrupt']);

    [$exit, $first] = mollyJson('molly:install-model', ['--destination' => $fixture['destination'], '--approve' => true]);

    expect($exit)->toBe(1)
        ->and($first['code'])->toBe('DOWNLOAD_INTERRUPTED')
        ->and($first['completed_bytes'])->toBe(6896720622)
        ->and(app(ModelRecords::class)->journal('gpt-oss:20b')['state'])->toBe('interrupted');

    $state->pull['gpt-oss:20b'] = 'success';
    bloomReadyModel();

    [$exit2, $second] = mollyJson('molly:install-model', ['--destination' => $fixture['destination'], '--approve' => true]);

    expect($exit2)->toBe(0)
        ->and($second['status'])->toBe('ready')
        ->and($second['resumed'])->toBeTrue();
});

it('Bloom plugin interface: refuses a concurrent model install when one is already in progress', function () {
    $fixture = bloomFaultInstallHost('m2-pro-16gb-external');
    bloomFaultFakeOllamaApi();
    $held = app(ModelRecords::class)->lock();

    try {
        [$exit, $result] = mollyJson('molly:install-model', ['--destination' => $fixture['destination'], '--approve' => true]);
    } finally {
        fclose($held);
    }

    expect($held)->not->toBeNull()
        ->and($exit)->toBe(1)
        ->and($result['code'])->toBe('INSTALL_IN_PROGRESS');
});
