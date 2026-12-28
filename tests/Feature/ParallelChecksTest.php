<?php

use Illuminate\Filesystem\Filesystem;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\Process;
use Laravel\Ai\Prompts\AgentPrompt;
use Sifrious\Molly\Actions\ReviewChanges;
use Sifrious\Molly\Agents\TarpitReviewer;
use Sifrious\Molly\Complexity\Structure\ReviewObservations;
use Sifrious\Molly\Complexity\Structure\StructureEvidence;
use Sifrious\Molly\Execution\Container;
use Sifrious\Molly\Settings\RunSettings;
use Sifrious\Molly\Workspace;
use Symfony\Component\Process\Exception\ProcessSignaledException;

require_once __DIR__.'/../Support/ParallelChecks.php';

it('runs verification and review concurrently and joins immutable evidence', function (): void {
    $directory = parallelCheckWorkspace();
    config(['molly.model' => 'application-model']);
    try {
        $progress = [];
        $result = runParallelChecks($directory, settings: new RunSettings('ollama', 'chosen-model', 15, 30, 3), recordBranches: function (array $branches) use (&$progress): void {
            $progress[] = $branches;
        });

        expect($progress)->toHaveCount(3);
        expect($progress[array_key_last($progress)])->toBe($result['branches']);
        expect(array_column($progress[0], 'status'))->toBe(['running', 'running']);
        expect(array_column($progress[array_key_last($progress)], 'status'))->toBe(['passed', 'passed']);
        expect($result['mode'])->toBe('parallel');
        expect($result['verification']['status'])->toBe('passed', json_encode($result));
        expect($result['verification']['tests'])->toBe(1);
        expect($result['review']['checks'])->toHaveCount(7);
        expect(array_column($result['branches'], 'status'))->toBe(['passed', 'passed']);
        $review = json_decode(file_get_contents($directory.'/review-start'), true);
        expect($review['model'])->toBe('chosen-model');
        expect($review['prompt']['before'])->toBe(['src/Example.php' => 'old']);
        expect($review['prompt']['after'])->toBe(['src/Example.php' => 'new']);
        expect($review['pid'])->not->toBe((int) file_get_contents($directory.'/verification-start'));
        expect(glob($directory.'/evidence/*-input.json'))->toBe([]);
        foreach ($result['branches'] as $branch) {
            expect($branch['finished_at'])->not->toBeNull();
            expect(is_file($branch['result_ref']))->toBeTrue();
            expect(fileperms($branch['result_ref']) & 0777)->toBe(0600);
        }
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
});

it('records the agent and model of the run settings on the review branch', function (RunSettings $settings, array $review): void {
    $directory = parallelCheckWorkspace('missing_junit');
    config(['molly.agent' => 'ollama', 'molly.model' => 'application-model']);
    try {
        $branches = array_column(runParallelChecks($directory, settings: $settings)['branches'], null, 'kind');

        expect([$branches['review']['provider'], $branches['review']['model']])->toBe($review)
            ->and([$branches['verification']['provider'], $branches['verification']['model']])->toBe([null, null]);
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
})->with([
    'Ollama' => [new RunSettings('ollama', 'chosen-model', 15, 30, 3), ['ollama', 'chosen-model']],
    'an agent without a model' => [new RunSettings('other', 'chosen-model', 15, 30, 3), ['other', null]],
]);

it('gives a child process the settings of the run once, apart from the sandbox settings and the provider', function (): void {
    $directory = parallelCheckWorkspace('missing_junit');
    $settings = new RunSettings('other', null, 15, 30, 3);
    $inputs = [];
    try {
        runParallelChecks($directory, settings: $settings, recordBranches: function () use ($directory, &$inputs): void {
            foreach (glob($directory.'/evidence/*-input.json') as $path) {
                $inputs[$path] = json_decode(file_get_contents($path), true);
            }
        });

        expect(array_column($inputs, 'settings'))->toBe([$settings->toArray(), $settings->toArray()])
            ->and(array_map(array_keys(...), array_column($inputs, 'config')))->toBe(array_fill(0, 2, ['molly.sandbox.allow_unsafe', 'molly.sandbox.container', 'ai.providers.ollama']));
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
});

it('runs the Pest of a check in the container of the image, and ends its container when the checks end', function (string $mode, string $status): void {
    $directory = parallelCheckWorkspace($mode);
    config(['molly.sandbox.container' => 'molly-verifier:local']);
    try {
        $stop = $mode === 'cancel' ? fn (): bool => is_file($directory.'/review-start') && is_file($directory.'/verification-start') : null;
        $result = withDockerOnPath($directory, fn (): array => runParallelChecks($directory, $stop));
        $log = file($directory.'/docker.log', FILE_IGNORE_NEW_LINES);
        $pest = glob($directory.'/evidence/pest-*');

        expect($result['verification']['status'])->toBe($status, json_encode($result['verification']))
            ->and($pest)->toHaveCount(1)
            ->and($log)->toHaveCount(2)
            ->and($log[0])->toStartWith('run --rm --init --pull never --name '.Container::name($pest[0]).' ')
            ->and($log[1])->toBe('rm --force '.Container::name($pest[0]));
        if ($mode === 'pass') {
            expect($result['verification']['isolation'])->toBe('container');
        }
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
})->with([
    'a check that ends' => ['pass', 'passed'],
    'a check that is stopped' => ['cancel', 'failed'],
]);

it('refuses a check whose input file holds no settings', function (): void {
    $input = tempnam(sys_get_temp_dir(), 'molly-check-');
    file_put_contents($input, json_encode(['kind' => 'review', 'result_ref' => $input.'.result', 'config' => []]));
    try {
        expect(fn () => $this->artisan('molly:check', ['input' => $input, 'output' => $input.'.result'])->run())
            ->toThrow(RuntimeException::class, 'CHECK_INPUT_INVALID');
    } finally {
        unlink($input);
    }
});

it('reviews with the settings in the input file, not the configuration of the child process', function (): void {
    $directory = parallelCheckWorkspace('missing_junit');
    try {
        $result = runParallelChecks($directory, settings: new RunSettings('other', null, 15, 30, 3));

        expect($result['review']['error'])->toBe('AGENT_INVALID: Choose amp or ollama for molly.agent.');
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
});

/** @return array{0: array<string, ?string>, 1: array<string, string>, 2: array<string, mixed>} */
function observedParallelChange(): array
{
    $body = '';
    for ($line = 1; $line <= 45; $line++) {
        $body .= "    \$parts[] = 'part {$line}';\n";
    }
    $before = ['src/Example.php' => "<?php\n\nfunction example(): string\n{\n    return 'old';\n}\n"];
    $after = ['src/Example.php' => "<?php\n\nfunction example(): string\n{\n{$body}    return implode('', \$parts);\n}\n"];

    return [$before, $after, ReviewObservations::from(app(StructureEvidence::class)->compare($before, $after), $before, $after)];
}

it('gives the review branch the same observations a serial review receives', function (): void {
    $directory = parallelCheckWorkspace();
    config(['molly.model' => 'snapshot-model', 'molly.timeout' => 15, 'ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://127.0.0.1:11434']]);
    [$before, $after, $packet] = observedParallelChange();
    try {
        $parallel = runParallelChecks($directory, before: $before, after: $after, structure: $packet);
        $received = json_decode(file_get_contents($directory.'/review-start'), true)['prompt'];

        expect($packet['observations'])->toHaveCount(1)
            ->and($received['structure'])->toBe($packet)
            ->and($parallel['review']['structure'])->toBe(ReviewObservations::summary($packet, []))
            ->and(array_column($parallel['branches'], 'status'))->toBe(['passed', 'passed'])
            ->and(glob($directory.'/evidence/*-input.json'))->toBe([]);

        TarpitReviewer::fake([['checks' => array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'The supplied change uses the existing function.']), 'findings' => []]])->preventStrayPrompts();
        $serial = app(ReviewChanges::class)->handle('Use the existing function.', $before, $after, runSettings(), structure: $packet);

        TarpitReviewer::assertPrompted(fn (AgentPrompt $prompt): bool => json_decode($prompt->prompt, true) === $received);
        expect($serial)->toBe($parallel['review']);
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
});

it('fails the review branch without asking the model when its observations are stale', function (): void {
    $directory = parallelCheckWorkspace();
    config(['molly.timeout' => 15]);
    [$before, $after, $packet] = observedParallelChange();
    try {
        $result = runParallelChecks($directory, before: $before, after: ['src/Example.php' => $after['src/Example.php']."\n"], structure: $packet);

        $branches = array_column($result['branches'], null, 'kind');
        expect($branches['review']['status'])->toBe('failed')
            ->and($result['review']['error'])->toStartWith('REVIEW_EVIDENCE_STALE:')
            ->and(is_file($directory.'/review-start'))->toBeFalse()
            ->and(glob($directory.'/evidence/*-input.json'))->toBe([]);
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
});

it('removes the review input with its observations when the run is stopped', function (): void {
    $directory = parallelCheckWorkspace('cancel');
    [$before, $after, $packet] = observedParallelChange();
    try {
        $result = runParallelChecks($directory, fn (): bool => is_file($directory.'/review-start') && is_file($directory.'/verification-start'), before: $before, after: $after, structure: $packet);

        expect(array_column($result['branches'], 'status'))->toBe(['cancelled', 'cancelled'])
            ->and(json_decode(file_get_contents($directory.'/review-start'), true)['prompt']['structure'])->toBe($packet)
            ->and(glob($directory.'/evidence/*-input.json'))->toBe([]);
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
});

it('refuses a check input whose observations are not an object', function (): void {
    $directory = sys_get_temp_dir().'/molly-check-input-'.bin2hex(random_bytes(8));
    mkdir($directory, 0700);
    $output = $directory.'/review.json';
    file_put_contents($directory.'/input.json', json_encode(['kind' => 'review', 'result_ref' => $output, 'settings' => runSettings()->toArray(), 'config' => [], 'structure' => 'measured']));
    try {
        expect(fn () => Artisan::call('molly:check', ['input' => $directory.'/input.json', 'output' => $output]))
            ->toThrow(RuntimeException::class, 'CHECK_INPUT_INVALID');
        expect(is_file($output))->toBeFalse();
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
});

it('preserves the other branch evidence when one check fails', function (string $mode, string $failed, string $passed): void {
    $directory = parallelCheckWorkspace($mode);
    try {
        $result = runParallelChecks($directory);

        $branches = array_column($result['branches'], null, 'kind');
        expect($branches[$failed]['status'])->toBe('failed', json_encode($result));
        expect($branches[$passed]['status'])->toBe('passed');
        expect($branches[$failed]['failure_classification'])->not->toBeNull();
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
})->with([
    ['missing_junit', 'verification', 'review'],
    ['review_fail', 'review', 'verification'],
]);

it('cancels both running checks and stops the Pest process', function (string $mode): void {
    $directory = parallelCheckWorkspace($mode);
    try {
        $result = runParallelChecks($directory, fn (): bool => is_file($directory.'/review-start') && is_file($directory.'/verification-start'));

        expect(array_column($result['branches'], 'status'))->toBe(['cancelled', 'cancelled']);
        expect($result['verification']['status'])->toBe('failed');
        expect($result['review']['checks'])->toBe([]);
        if (function_exists('posix_kill')) {
            $pid = (int) file_get_contents($directory.'/verification-start');
            $deadline = microtime(true) + 2;
            while (@posix_kill($pid, 0) && microtime(true) < $deadline) {
                usleep(10000);
            }
            expect(@posix_kill($pid, 0))->toBeFalse();
        }
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
})->with(['cancel', 'stubborn_cancel']);

it('rejects missing and mismatched branch results', function (string $body): void {
    $directory = parallelCheckWorkspace();
    file_put_contents($directory.'/artisan', '<?php '.$body);
    try {
        $result = runParallelChecks($directory);

        expect(array_column($result['branches'], 'status'))->toBe(['failed', 'failed']);
        expect(array_column($result['branches'], 'failure_classification'))->toBe(['branch_result_invalid', 'branch_result_invalid']);
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
})->with([
    'missing' => 'exit(0);',
    'invalid JSON' => 'file_put_contents($argv[3], "broken");',
    'wrong branch' => 'file_put_contents($argv[3], json_encode(["branch_id" => "other", "attempt_id" => "other", "status" => "passed", "result" => []]));',
]);

it('reports timeouts without discarding the completed branch', function (string $mode, string $timedOut): void {
    $directory = parallelCheckWorkspace($mode);
    config(['molly.timeout' => 1, 'molly.test_timeout' => 1]);
    try {
        $result = runParallelChecks($directory);

        $branches = array_column($result['branches'], null, 'kind');
        expect($branches[$timedOut]['status'])->toBe('timed_out', json_encode($result));
        expect($branches[$timedOut === 'review' ? 'verification' : 'review']['status'])->toBe('passed');
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
})->with([['test_timeout', 'verification'], ['review_timeout', 'review']]);

it('stops a Pest descendant after the verification wrapper crashes', function (): void {
    $directory = parallelCheckWorkspace('wrapper_crash');
    try {
        $result = runParallelChecks($directory);

        expect($result['branches'][0]['status'])->toBe('failed');
        expect($result['branches'][1]['status'])->toBe('passed', json_encode($result));
        $pid = (int) file_get_contents($directory.'/verification-start');
        $deadline = microtime(true) + 2;
        while (@posix_kill($pid, 0) && microtime(true) < $deadline) {
            usleep(10000);
        }
        expect(@posix_kill($pid, 0))->toBeFalse();
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
});

it('rejects a delayed check from an earlier workspace lease', function (): void {
    $directory = parallelCheckWorkspace();
    try {
        $workspace = new Workspace($directory);
        $oldLease = $workspace->exclusively(fn (string $lease): string => $lease);
        $workspace->exclusively(fn (): null => null);

        expect(fn () => $workspace->duringCheck($oldLease, fn (): bool => true))
            ->toThrow(RuntimeException::class, 'WORKSPACE_LEASE_EXPIRED');
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
});

it('keeps the workspace busy after the parent exits while a check holds its lease', function (): void {
    $directory = parallelCheckWorkspace();
    $autoload = var_export(dirname(__DIR__, 2).'/vendor/autoload.php', true);
    $bootstrap = '<?php require '.$autoload.'; $app = Orchestra\\Testbench\\Foundation\\Application::create(options: ["extra" => ["dont-discover" => ["*"]]]); $app->make(Illuminate\\Contracts\\Console\\Kernel::class)->bootstrap();';
    file_put_contents($directory.'/check.php', $bootstrap.<<<'CHILD'
(new Sifrious\Molly\Workspace(__DIR__))->duringCheck($argv[1], function () {
    file_put_contents(__DIR__.'/check-ready', (string) getmypid());
    $deadline = microtime(true) + 5;
    while (! is_file(__DIR__.'/release-check') && microtime(true) < $deadline) {
        usleep(10000);
    }
});
CHILD);
    file_put_contents($directory.'/parent.php', $bootstrap.<<<'PARENT'
(new Sifrious\Molly\Workspace(__DIR__))->exclusively(function (string $lease) {
    $check = Illuminate\Support\Facades\Process::start([PHP_BINARY, __DIR__.'/check.php', $lease]);
    $deadline = microtime(true) + 3;
    while (! is_file(__DIR__.'/check-ready') && microtime(true) < $deadline) {
        usleep(10000);
    }
    posix_kill(getmypid(), SIGKILL);
});
PARENT);
    try {
        expect(fn () => Process::timeout(5)->run([PHP_BINARY, $directory.'/parent.php']))
            ->toThrow(ProcessSignaledException::class);

        expect(is_file($directory.'/check-ready'))->toBeTrue();
        expect(fn () => (new Workspace($directory))->exclusively(fn (): bool => true))
            ->toThrow(RuntimeException::class, 'WORKSPACE_BUSY');
        file_put_contents($directory.'/release-check', 'release');
        $pid = (int) file_get_contents($directory.'/check-ready');
        $deadline = microtime(true) + 3;
        while (@posix_kill($pid, 0) && microtime(true) < $deadline) {
            usleep(10000);
        }
        expect((new Workspace($directory))->exclusively(fn (): bool => true))->toBeTrue();
    } finally {
        file_put_contents($directory.'/release-check', 'release');
        (new Filesystem)->deleteDirectory($directory);
    }
});

it('refuses a symlinked workspace lease before starting checks', function (): void {
    $directory = parallelCheckWorkspace();
    mkdir($directory.'/.molly', 0700);
    file_put_contents($directory.'/other', 'unchanged');
    symlink($directory.'/other', $directory.'/.molly/checks.lease');
    try {
        expect(fn () => (new Workspace($directory))->exclusively(fn (): bool => true))
            ->toThrow(RuntimeException::class, 'WORKSPACE_LOCK_INVALID');
        expect(file_get_contents($directory.'/other'))->toBe('unchanged');
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
});

it('stops active child actions when recording branch progress fails', function (): void {
    $directory = parallelCheckWorkspace('stubborn_cancel');
    $record = function () use ($directory): never {
        $deadline = microtime(true) + 5;
        while ((! is_file($directory.'/review-start') || ! is_file($directory.'/verification-start')) && microtime(true) < $deadline) {
            usleep(10000);
        }
        throw new RuntimeException('Cannot save branch progress.');
    };
    try {
        expect(fn () => runParallelChecks($directory, recordBranches: $record))
            ->toThrow(RuntimeException::class, 'Cannot save branch progress.');

        $review = json_decode(file_get_contents($directory.'/review-start'), true);
        $pids = [$review['pid'], (int) file_get_contents($directory.'/verification-start')];
        foreach ($pids as $pid) {
            $deadline = microtime(true) + 2;
            while (@posix_kill($pid, 0) && microtime(true) < $deadline) {
                usleep(10000);
            }
            expect(@posix_kill($pid, 0))->toBeFalse();
        }
        expect(glob($directory.'/evidence/*-input.json'))->toBe([]);
        expect((new Workspace($directory))->exclusively(fn (): bool => true))->toBeTrue();
    } finally {
        (new Filesystem)->deleteDirectory($directory);
    }
});

it('stops descendants if a child creates its process group during cancellation', function (): void {
    $directory = parallelCheckWorkspace();
    file_put_contents($directory.'/artisan', <<<'CHILD'
<?php
$input = json_decode(file_get_contents($argv[2]), true);
$kind = $input['kind'];
$output = $argv[3];
pcntl_async_signals(true);
pcntl_signal(SIGTERM, function () use ($kind, $output): never {
    posix_setsid();
    file_put_contents($output.'.group', (string) getmypid());
    $pid = pcntl_fork();
    if ($pid === 0) {
        pcntl_signal(SIGTERM, SIG_IGN);
        file_put_contents(getcwd().'/'.$kind.'-descendant', (string) getmypid());
        sleep(30);
        exit(0);
    }
    $deadline = microtime(true) + 1;
    while (! is_file(getcwd().'/'.$kind.'-descendant') && microtime(true) < $deadline) {
        usleep(1000);
    }
    exit(0);
});
file_put_contents(getcwd().'/'.$kind.'-ready', 'ready');
while (true) {
    usleep(10000);
}
CHILD);
    $record = function () use ($directory): never {
        $deadline = microtime(true) + 5;
        while ((! is_file($directory.'/review-ready') || ! is_file($directory.'/verification-ready')) && microtime(true) < $deadline) {
            usleep(10000);
        }
        throw new RuntimeException('Cannot save branch progress.');
    };
    try {
        expect(fn () => runParallelChecks($directory, recordBranches: $record))
            ->toThrow(RuntimeException::class, 'Cannot save branch progress.');

        foreach (['verification', 'review'] as $kind) {
            $pid = (int) file_get_contents($directory.'/'.$kind.'-descendant');
            $deadline = microtime(true) + 2;
            while (@posix_kill($pid, 0) && microtime(true) < $deadline) {
                usleep(10000);
            }
            expect(@posix_kill($pid, 0))->toBeFalse();
        }
    } finally {
        foreach (glob($directory.'/*-descendant') as $path) {
            @posix_kill((int) file_get_contents($path), 9);
        }
        (new Filesystem)->deleteDirectory($directory);
    }
});
