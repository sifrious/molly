<?php

use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Sifrious\Molly\Acceptance\BloomHostInspector;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Agents\TarpitReviewer;

require_once __DIR__.'/../Support/RunnableLaravelWorkspace.php';

/*
 * M05.3: the Terminal workflow needs neither Bloom nor a private Sifrious service or package.
 *
 * The workflow test runs create, start, show, status and doctor on a machine that has no Bloom:
 * HOME is an empty directory, so there is no Bloom Plugins directory and no needs-you hub file,
 * and BLOOM_APP and BLOOM_PLUGINS_DIR are unset. Three inventories are read after the run:
 *
 * - Bloom host: the container hands out one BloomHostInspector, and its inspection count must be 0.
 *   A workflow that never reads the process list for Bloom cannot depend on Bloom running.
 * - Processes: `open`, `osascript`, `Bloom` and `bloom` come first on PATH as scripts that write
 *   their arguments to a log. The log must not exist. This catches a launch of, or an Apple event
 *   to, Bloom. It does not list every child process.
 * - Network: every request through Laravel's HTTP client is recorded, and each one must go to the
 *   loopback Ollama address. Only the model and the review are faked.
 *
 * The lockfile test reads where each locked package comes from. A private package would need a
 * `repositories` entry, a `sifrious/*` name, or a source other than Packagist, crates.io or npm.
 */
beforeEach(function (): void {
    // Under /tmp so Pest's path-derived test class names stay short on every host.
    $this->root = '/tmp/molly-no-bloom-'.bin2hex(random_bytes(8));
    $this->home = $this->root.'/home';
    $this->shims = $this->root.'/shims';
    $this->tripwire = $this->root.'/tripwire.log';
    File::ensureDirectoryExists($this->home);
    File::ensureDirectoryExists($this->shims);
    foreach (['open', 'osascript', 'Bloom', 'bloom'] as $name) {
        File::put($this->shims.'/'.$name, "#!/bin/sh\necho \"$name \$*\" >> ".escapeshellarg($this->tripwire)."\nexit 1\n");
        chmod($this->shims.'/'.$name, 0755);
    }

    $this->saved = [];
    foreach (['HOME' => $this->home, 'MOLLY_HOME' => $this->root.'/molly-home', 'BLOOM_APP' => null, 'BLOOM_PLUGINS_DIR' => null] as $name => $value) {
        $this->saved[$name] = [getenv($name), $_ENV[$name] ?? null, $_SERVER[$name] ?? null];
        putenv($value === null ? $name : $name.'='.$value);
        unset($_ENV[$name], $_SERVER[$name]);
        if ($value !== null) {
            $_ENV[$name] = $_SERVER[$name] = $value;
        }
    }
    // The values config/molly.php works out from HOME on a machine that has set nothing.
    config([
        'molly.knowledge.database' => $this->root.'/knowledge.sqlite',
        'molly.hub' => ['settings' => $this->home.'/.config/needs-you/molly', 'url' => null, 'token' => null, 'timeout' => 3, 'retry_seconds' => 300],
        'molly.command_log.hub.config_file' => $this->home.'/.config/needs-you/config',
        'ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://127.0.0.1:11434'],
        'molly.agent' => 'ollama',
    ]);
});

afterEach(function (): void {
    foreach ($this->saved as $name => [$env, $envArray, $server]) {
        putenv($env === false ? $name : $name.'='.$env);
        unset($_ENV[$name], $_SERVER[$name]);
        if ($envArray !== null) {
            $_ENV[$name] = $envArray;
        }
        if ($server !== null) {
            $_SERVER[$name] = $server;
        }
    }
    File::deleteDirectory($this->root);
});

it('completes the Terminal workflow without reading, starting or calling Bloom or a private service', function (): void {
    $workspace = runnableLaravelWorkspace($this->root.'/app');
    $bloom = new BloomHostInspector(processListing: '', pluginsDirectory: $this->home.'/Library/Application Support/Bloom/Plugins');
    $this->app->instance(BloomHostInspector::class, $bloom);
    Http::fake(['127.0.0.1:11434/*' => Http::response(['models' => []])]);
    ChangeWriter::fake([['summary' => 'Return Hello.', 'files' => [['path' => 'app/Greeting.php', 'content' => str_replace("'Hi'", "'Hello'", File::get($workspace.'/app/Greeting.php'))]]]])->preventStrayPrompts();
    TarpitReviewer::fake([['checks' => array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'No finding in the selected files.']), 'findings' => []]])->preventStrayPrompts();

    [$run, $shown] = inDirectoryWithPath($workspace, $this->shims.PATH_SEPARATOR.getenv('PATH'), function () use ($workspace): array {
        [$exit, $task] = mollyJson('molly:create', ['prompt' => 'Return Hello from App\Greeting::text().', '--workspace' => $workspace, '--file' => ['app/Greeting.php'], '--test' => 'tests/Feature/GreetingTest.php', '--name' => 'no-bloom']);
        expect($exit)->toBe(0, json_encode($task));

        [$exit, $run] = mollyJson('molly:start', ['task' => 'no-bloom']);
        expect($exit)->toBe(0, json_encode($run['report']['verification'] ?? $run));

        [$exit, $shown] = mollyJson('molly:show', ['run' => $run['id']]);
        expect($exit)->toBe(0, json_encode($shown));

        // Status and doctor report on this machine. Their exit codes depend on Ollama and the sandbox, not on Bloom.
        mollyJson('molly:status', ['--workspace' => $workspace]);
        mollyJson('molly:doctor', ['--workspace' => $workspace]);

        return [$run, $shown];
    });

    expect($run['status'])->toBe('completed')
        ->and($run['report']['verification']['status'])->toBe('passed')
        ->and($run['report']['verification']['command'][1])->toBe($workspace.'/vendor/bin/pest')
        ->and($shown['status'])->toBe('completed')
        ->and(File::get($workspace.'/app/Greeting.php'))->toContain("return 'Hello';");

    $hosts = Http::recorded()->map(fn (array $pair): string => parse_url($pair[0]->url(), PHP_URL_HOST).':'.parse_url($pair[0]->url(), PHP_URL_PORT))->unique()->values()->all();

    expect($bloom->inspections)->toBe(0)
        ->and(File::exists($this->tripwire))->toBeFalse(File::exists($this->tripwire) ? File::get($this->tripwire) : '')
        ->and($hosts)->toBe(['127.0.0.1:11434'])
        ->and(File::exists($this->home.'/Library'))->toBeFalse()
        ->and(File::exists($this->home.'/.config/needs-you'))->toBeFalse();
    Http::assertNotSent(fn (Request $request): bool => $request->hasHeader('Authorization'));
});

it('locks every Composer, Cargo and npm package to a public registry and requires no sifrious package', function (): void {
    $root = dirname(__DIR__, 2);
    $composer = json_decode(File::get($root.'/composer.json'), true, flags: JSON_THROW_ON_ERROR);
    $lock = json_decode(File::get($root.'/composer.lock'), true, flags: JSON_THROW_ON_ERROR);
    $locked = [...$lock['packages'], ...$lock['packages-dev']];
    $required = array_keys([...$composer['require'], ...$composer['require-dev']]);
    $private = fn (string $name): bool => str_starts_with($name, 'sifrious/') || str_contains($name, 'bloom');

    $offPackagist = array_column(array_filter($locked, fn (array $package): bool => ($package['notification-url'] ?? '') !== 'https://packagist.org/downloads/'), 'name');
    $cargoSources = array_values(array_unique(preg_match_all('/^source = "([^"]+)"$/m', File::get($root.'/Cargo.lock'), $found) > 0 ? $found[1] : []));
    $npm = json_decode(File::get($root.'/package-lock.json'), true, flags: JSON_THROW_ON_ERROR)['packages'];
    $offNpm = array_keys(array_filter($npm, fn (array $package, string $path): bool => $path !== '' && ! str_starts_with($package['resolved'] ?? '', 'https://registry.npmjs.org/'), ARRAY_FILTER_USE_BOTH));

    expect($composer)->not->toHaveKey('repositories')
        ->and(count($locked))->toBeGreaterThan(100)
        ->and(array_values(array_filter($required, $private)))->toBe([])
        ->and(array_values(array_filter(array_column($locked, 'name'), $private)))->toBe([])
        ->and($offPackagist)->toBe([])
        ->and($cargoSources)->toBe(['registry+https://github.com/rust-lang/crates.io-index'])
        ->and($offNpm)->toBe([])
        ->and(array_values(array_filter(array_keys($npm), fn (string $path): bool => str_contains($path, 'sifrious') || str_contains($path, 'bloom'))))->toBe([]);
});
