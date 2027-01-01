<?php

use Illuminate\Filesystem\Filesystem;
use Illuminate\Http\Client\Factory as HttpFactory;
use Illuminate\Process\Factory as ProcessFactory;
use Illuminate\Support\Arr;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Process as ProcessFacade;
use PHPUnit\Framework\Assert;
use Sifrious\Molly\Actions\ResolveEffectiveRunConfig;
use Sifrious\Molly\Classification\ChoiceClassification;
use Sifrious\Molly\Classification\ChoiceClassifier;
use Sifrious\Molly\Conversations\Conversation;
use Sifrious\Molly\Conversations\ConversationStore;
use Sifrious\Molly\Models\Orb;
use Sifrious\Molly\Settings\RunSettings;
use Sifrious\Molly\Tests\Support\FakeChoiceClassifier;
use Sifrious\Molly\Tests\TestCase;
use Symfony\Component\Console\Output\BufferedOutput;
use Symfony\Component\Process\Process;

// These suites construct their subjects directly. Keep them on Pest's base case
// instead of booting Testbench for every dataset row.
$standaloneUnitDirectories = ['Contracts', 'Execution', 'Journal', 'Lessons', 'Loop', 'Tui', 'Verification', 'Work'];
$laravelUnitTargets = array_filter(
    glob(__DIR__.'/Unit/*') ?: [],
    static fn (string $path): bool => ! in_array(basename($path), $standaloneUnitDirectories, true),
);
pest()->extend(TestCase::class)->in('Feature', ...$laravelUnitTargets);

/** Manifest digests of the Ollama models on the acceptance Mac, as the bundled catalogue records them. */
const GPT_OSS_20B_DIGEST = '17052f91a42e97930aa6e28a6c6c06a983e6a58dbb00434885a0cf5313e376f7';
const GPT_OSS_120B_CODE_DIGEST = '4dda6ee4a98ead297f4cdeae389ecdc1963ed4cad90b10c8a11e1cc2a7b0fcaf';
const GPT_OSS_120B_DIGEST = 'a951a23b46a1f6093dafee2ea481d634b4e31ac720a8a16f3f91e04f5a40ecd9';

/** The Tuitor pack digest of the fixture pack in LessonMapTest and LessonCommandTest, computed outside Molly with Tuitor's shasum pipeline. */
const LESSON_FIXTURE_DIGEST = '11aae9287b69ea23e86a139b71a22b56eadc6e65a738d68645dffc2091f452cb';

/*
 * GitHub's runners have no global Git identity, so a test commit that relies on one passes on a
 * developer's machine and fails in CI. Point Git at a private global config with a test identity
 * for this process and every process it starts, so each commit a test makes, and each script that
 * checks for an identity, sees the same settings everywhere and none of the developer's own.
 */
(static function (): void {
    $config = tempnam(sys_get_temp_dir(), 'molly-gitconfig-');
    file_put_contents($config, "[user]\n\tname = Molly Tests\n\temail = tests@example.com\n[commit]\n\tgpgsign = false\n[tag]\n\tgpgsign = false\n");
    putenv('GIT_CONFIG_GLOBAL='.$config);
    $_ENV['GIT_CONFIG_GLOBAL'] = $_SERVER['GIT_CONFIG_GLOBAL'] = $config;
    $owner = getmypid();
    register_shutdown_function(static function () use ($config, $owner): void {
        if (getmypid() === $owner) {
            @unlink($config);
        }
    });
})();

/*
 * A Git hook runs with GIT_DIR, GIT_INDEX_FILE and GIT_WORK_TREE set to the repository being
 * committed. A test that runs git in a temporary workspace would then commit to that repository
 * instead. Drop them so the pre-commit hook and a plain `pest` run behave the same.
 */
foreach (['GIT_DIR', 'GIT_WORK_TREE', 'GIT_INDEX_FILE', 'GIT_PREFIX', 'GIT_COMMON_DIR', 'GIT_OBJECT_DIRECTORY'] as $gitVariable) {
    putenv($gitVariable);
    unset($_ENV[$gitVariable], $_SERVER[$gitVariable]);
}

/**
 * Root ignores file modes, so a test that takes write permission away cannot fail there.
 * Skip it with the reason instead of reporting a failure that says nothing about Molly.
 */
function skipWhenRootIgnoresPermissions(): void
{
    if (function_exists('posix_geteuid') && posix_geteuid() === 0) {
        test()->markTestSkipped('Root ignores file permissions, so this check cannot fail. Run the suite as a normal user.');
    }
}

/** @return list<Conversation> every conversation Molly has saved, in the order of the file names */
function savedConversations(): array
{
    return iterator_to_array(app(ConversationStore::class)->each(), false);
}

/**
 * No test may turn the Testbench skeleton at base_path() into a Git repository. Record what
 * the skeleton holds before the suite and fail the run if a repository or bind marker appears.
 */
function testbenchSkeletonGitMarkers(): array
{
    $skeleton = dirname(__DIR__).'/vendor/orchestra/testbench-core/laravel';

    return array_values(array_filter([$skeleton.'/.git', $skeleton.'/README.molly-bind'], 'file_exists'));
}

(static function (): void {
    $before = testbenchSkeletonGitMarkers();
    register_shutdown_function(static function () use ($before): void {
        $gained = array_diff(testbenchSkeletonGitMarkers(), $before);
        if ($gained !== []) {
            fwrite(STDERR, PHP_EOL.'The test run created '.implode(', ', $gained).'. Bind a temporary checkout from commitGitWorkspace() instead of base_path().'.PHP_EOL);
            exit(1);
        }
    });
})();

/**
 * The settings a run uses in this test: the configuration the test has set, with $overrides on top.
 *
 * @param  array<string, mixed>  $overrides
 */
function runSettings(array $overrides = []): RunSettings
{
    return app(ResolveEffectiveRunConfig::class)->handle($overrides);
}

function writeProtectedTest(string $workspace, string $path = 'tests/GreetingTest.php', string $contents = '<?php it("exists", fn () => expect(true)->toBeTrue());'): string
{
    File::ensureDirectoryExists($workspace.'/'.dirname($path));
    File::put($workspace.'/'.$path, $contents);

    return hash('sha256', $contents);
}

/**
 * Make a test workspace a Git checkout and commit everything in it, as a user does
 * before creating a task. Molly never creates the repository itself. Returns HEAD.
 */
function commitGitWorkspace(string $workspace, string $message = 'Start'): string
{
    $git = static function (array $arguments) use ($workspace): string {
        $process = new Process(['git', '-c', 'user.name=Molly Tests', '-c', 'user.email=tests@example.com', '-c', 'commit.gpgsign=false', '-C', $workspace, ...$arguments]);
        $process->mustRun();

        return trim($process->getOutput());
    };
    if (! file_exists($workspace.'/.git')) {
        $git(['init', '--quiet']);
    }
    $git(['add', '-A']);
    $git(['commit', '--quiet', '--allow-empty', '-m', $message]);

    return $git(['rev-parse', 'HEAD']);
}

/**
 * Open the Jev gate for one test and bind a deterministic classifier in place of Laravel AI.
 * Pass available: false to prove the enabled-but-unavailable state.
 */
function fakeJev(Closure|ChoiceClassification|Throwable|null $answer = null, bool $available = true): FakeChoiceClassifier
{
    config(['molly.jev.enabled' => true, 'ai.providers.typesafe.key' => 'test-key']);
    $fake = new FakeChoiceClassifier($answer, $available);
    app()->instance(ChoiceClassifier::class, $fake);

    return $fake;
}

/** @param list<string> $options */
function jevChoice(string $choice, array $options = ['continue', 'retry', 'stop', 'needs_review'], float $confidence = 0.9, ?string $model = 'jev-latest'): ChoiceClassification
{
    return new ChoiceClassification($choice, array_replace(array_fill_keys($options, 0.0), [$choice => 1.0]), $confidence, $model);
}

/**
 * Build a Testbench Artisan process that runs a Molly command in its own PHP process, the way
 * a shell would. The package manifest goes to a private cache, because in-process tests
 * rewrite Testbench's shared bootstrap cache without this package's service provider.
 *
 * @param  list<string>  $arguments
 * @param  array<string, string>  $env
 */
function testbenchProcess(array $arguments, array $env = [], float $timeout = 60): Process
{
    static $cache = null;
    if ($cache === null) {
        $cache = sys_get_temp_dir().'/molly-testbench-cache-'.getmypid();
        File::ensureDirectoryExists($cache);
        // No facade here: the last test may leave an application without the files binding.
        register_shutdown_function(fn () => (new Filesystem)->deleteDirectory($cache));
    }
    $package = dirname(__DIR__);

    return new Process(
        [PHP_BINARY, $package.'/vendor/bin/testbench', ...$arguments],
        $package,
        ['APP_PACKAGES_CACHE' => $cache.'/packages.php', 'APP_SERVICES_CACHE' => $cache.'/services.php', ...$env],
        timeout: $timeout,
    );
}

/**
 * A workspace shaped like a fresh Laravel app: Tests\TestCase on Testbench, which
 * sets an application key and loads the workspace's routes/web.php in the web
 * middleware group as Laravel does, and the tests/Pest.php that `pest --init`
 * writes, with RefreshDatabase commented out.
 * Pest reads tests/Pest.php from the directory above the autoloader it loads, so
 * the workspace gets its own autoloader and Pest entry point over Molly's vendor.
 */
function laravelShapedWorkspace(): string
{
    // Pest derives a namespace from the test path, and some system temp paths contain segments PHP rejects.
    $workspace = '/tmp/molly-authored-'.bin2hex(random_bytes(8));
    $vendor = dirname(__DIR__).'/vendor';
    foreach (['app', 'routes', 'tests/Feature', 'tests/Unit', 'vendor/bin', 'vendor/pestphp/pest/bin'] as $directory) {
        File::ensureDirectoryExists($workspace.'/'.$directory);
    }
    File::put($workspace.'/routes/web.php', '<?php');
    File::copy($vendor.'/pestphp/pest/bin/pest', $workspace.'/vendor/pestphp/pest/bin/pest');
    File::put($workspace.'/vendor/bin/pest', "<?php\n\ninclude __DIR__.'/../pestphp/pest/bin/pest';\n");
    File::put($workspace.'/vendor/autoload.php', "<?php\n\n\$loader = require ".var_export($vendor.'/autoload.php', true).";\n\$loader->addPsr4('Tests\\\\', __DIR__.'/../tests/');\n\$loader->addPsr4('App\\\\', __DIR__.'/../app/');\n\nreturn \$loader;\n");
    File::put($workspace.'/phpunit.xml', '<?xml version="1.0" encoding="UTF-8"?><phpunit bootstrap="vendor/autoload.php"><testsuites><testsuite name="Workspace"><directory>tests</directory></testsuite></testsuites></phpunit>');
    File::put($workspace.'/tests/TestCase.php', <<<'PHP'
        <?php

        namespace Tests;

        abstract class TestCase extends \Orchestra\Testbench\TestCase
        {
            protected function defineEnvironment($app): void
            {
                // Keep child Pest processes independent of the developer's Testbench .env.
                $app['config']->set('session.driver', 'array');
                $app['config']->set('database.default', 'sqlite');
                $app['config']->set('database.connections.sqlite.database', ':memory:');
                // A fresh application has APP_KEY in .env; the web middleware needs it.
                $app['config']->set('app.key', 'base64:'.base64_encode(str_repeat('k', 32)));
            }

            protected function defineWebRoutes($router): void
            {
                require __DIR__.'/../routes/web.php';
            }
        }

        PHP);
    File::put($workspace.'/tests/Pest.php', "<?php\n\nuse Illuminate\\Foundation\\Testing\\RefreshDatabase;\nuse Tests\\TestCase;\n\npest()->extend(TestCase::class)\n // ->use(RefreshDatabase::class)\n    ->in('Feature');\n");
    commitGitWorkspace($workspace);

    return $workspace;
}

/** A routes/web.php that adds GET /ready returning exactly {"ready":true}. */
function readyRoute(): string
{
    return File::get(__DIR__.'/Fixtures/docs/ready-route.php');
}

/** @return array{0: int, 1: array<string, mixed>} */
function mollyJson(string $command, array $parameters): array
{
    // Its own buffer, because a command that runs inside this one replaces what Artisan::output() returns.
    $output = new BufferedOutput;
    $exit = Artisan::call($command, [...$parameters, '--json' => true], $output);

    return [$exit, json_decode($output->fetch(), true, flags: JSON_THROW_ON_ERROR)];
}

/**
 * A Laravel application in a temporary directory whose artisan boots tests/Fixtures/queued-runtime.php:
 * a SQLite database queue, fake model and review agents, real Pest checks, and one saved task with
 * a queued start job. The task changes app/Flag.php, and tests/QueuedFlagTest.php checks it.
 * $retryAfter is the queue's retry_after in seconds and $testTimeout is molly.test_timeout. The Pest
 * test sleeps $testSleep seconds first, so a check can still be running when a test signals it.
 * Create hold in the root to make the fake model wait, and remove it to let the model answer.
 */
function queuedExecutionFixture(bool $duplicate = false, bool $fail = false, bool $stop = false, int $retryAfter = 120, int $testSleep = 0, int $testTimeout = 5): string
{
    $root = sys_get_temp_dir().'/molly-queue-'.bin2hex(random_bytes(8));
    foreach (['app', 'tests', 'storage/logs', 'storage/framework/views', 'bootstrap/cache'] as $path) {
        mkdir($root.'/'.$path, 0700, true);
    }
    symlink(dirname(__DIR__).'/vendor', $root.'/vendor');
    touch($root.'/database.sqlite');
    file_put_contents($root.'/runtime.json', json_encode(['duplicate' => $duplicate, 'stop' => $stop, 'retry_after' => $retryAfter, 'test_timeout' => $testTimeout], JSON_THROW_ON_ERROR));
    file_put_contents($root.'/artisan', '<?php define("MOLLY_QUEUE_TEST_ROOT", __DIR__); require '.var_export(__DIR__.'/Fixtures/queued-runtime.php', true).';');
    file_put_contents($root.'/app/Flag.php', "<?php\nreturn false;\n");
    file_put_contents($root.'/phpunit.xml', '<phpunit bootstrap="vendor/autoload.php" cacheDirectory="storage/phpunit"><testsuites><testsuite name="Flag"><directory>tests</directory></testsuite></testsuites></phpunit>');
    $assertion = $fail ? 'assertFalse' : 'assertTrue';
    file_put_contents($root.'/tests/QueuedFlagTest.php', str_replace(['ASSERTION', 'SLOW'], [$assertion, $testSleep > 0 ? 'sleep('.$testSleep.');' : ''], <<<'PHPTEST'
<?php
final class QueuedFlagTest extends PHPUnit\Framework\TestCase
{
    public function test_flag_value(): void
    {
        SLOW
        $this->ASSERTION(require dirname(__DIR__).'/app/Flag.php');
    }
}
PHPTEST));
    commitGitWorkspace($root);
    try {
        $setup = new Process([PHP_BINARY, $root.'/artisan', 'fixture:setup', '--no-interaction'], $root, timeout: 15);
        $setup->run();
        expect($setup->isSuccessful())->toBeTrue($setup->getOutput().$setup->getErrorOutput());
    } catch (Throwable $exception) {
        File::deleteDirectory($root);
        throw $exception;
    }

    return $root;
}

/** @return array{task: array, runs: list<array>, jobs: int, failed: list<array>} */
function queuedExecutionState(string $root): array
{
    $database = new PDO('sqlite:'.$root.'/database.sqlite');
    $runs = $database->query('select * from molly_runs order by created_at, rowid')->fetchAll(PDO::FETCH_ASSOC);
    foreach ($runs as &$run) {
        $run['report'] = json_decode($run['report'], true, flags: JSON_THROW_ON_ERROR);
    }

    return ['task' => $database->query('select * from molly_tasks')->fetch(PDO::FETCH_ASSOC), 'runs' => $runs, 'jobs' => (int) $database->query('select count(*) from jobs')->fetchColumn(), 'failed' => $database->query('select * from failed_jobs')->fetchAll(PDO::FETCH_ASSOC)];
}

/** @return list<string> "pid command" for each live process whose command line contains $needle. */
function processesMentioning(string $needle): array
{
    $listing = new Process(['ps', '-A', '-o', 'pid=,command=']);
    $listing->run();
    $self = getmypid();

    return array_values(array_filter(array_map('trim', explode("\n", $listing->getOutput())), fn (string $line): bool => $line !== ''
        && str_contains($line, $needle) && (int) $line !== $self && ! str_contains($line, ' ps -A -o ')));
}

/** A pid that belonged to a process that has exited. */
function exitedPid(): int
{
    // Process::getPid() is null once the process has exited, so read it while the process runs.
    $gone = new Process(['sleep', '30']);
    $gone->start();
    $pid = $gone->getPid();
    $gone->stop(0);

    return $pid;
}

/** Wait up to $seconds for $condition, then fail with $message. */
function waitUntil(Closure $condition, string $message, float $seconds = 20): void
{
    $deadline = microtime(true) + $seconds;
    while (! $condition()) {
        if (microtime(true) >= $deadline) {
            throw new RuntimeException('Timed out: '.$message);
        }
        usleep(20000);
    }
}

/**
 * Return $pid for posix_kill, or fail the test when the process already ended. Symfony's getPid() returns
 * null after exit, and posix_kill(0) or posix_kill(-0) signals every process in the caller's group.
 */
function livePid(?int $pid, string $what): int
{
    if ($pid === null || $pid <= 0) {
        Assert::fail("Cannot signal {$what}: it has no usable pid (null, 0 or negative), so it already ended or never started. No signal was sent.");
    }

    return $pid;
}

/**
 * Start $command through /bin/sh as its own process group, the way a terminal runs a foreground
 * command, so Ctrl-C can be sent with posix_kill(-$pid, SIGINT). The shell uses setsid where it
 * exists, because dash, the /bin/sh of Linux runners, turns job control off without a terminal,
 * and job control elsewhere, as on macOS. Its output goes to $base.out and $base.err, and its
 * exit status to $base.exit.
 *
 * @param  list<string>  $command
 * @return array{shell: Process, pid: int}
 */
function startInOwnProcessGroup(array $command, string $cwd, string $base): array
{
    $script = 'if command -v setsid >/dev/null 2>&1; then detach=setsid; else detach=; set -m; fi; $detach "$@" >"$0.out" 2>"$0.err" & echo $! >"$0.pid.tmp" && mv "$0.pid.tmp" "$0.pid"; wait $!; echo $? >"$0.exit"';
    $shell = new Process(['/bin/sh', '-c', $script, $base, ...$command], $cwd, timeout: 120);
    $shell->start();
    waitUntil(fn (): bool => is_file($base.'.pid'), 'the command started');
    $pid = (int) file_get_contents($base.'.pid');
    // setsid moves the command into its group after the shell forks it.
    waitUntil(fn (): bool => posix_getpgid($pid) === $pid || is_file($base.'.exit'), 'the command leads its own process group');

    return ['shell' => $shell, 'pid' => $pid];
}

/** @return list<int> the live processes in process group $pgid */
function processGroupMembers(int $pgid): array
{
    $listing = new Process(['ps', '-A', '-o', 'pid=,pgid=']);
    $listing->run();
    $members = [];
    foreach (explode("\n", trim($listing->getOutput())) as $line) {
        [$pid, $group] = array_map(intval(...), preg_split('/\s+/', trim($line)) + [0, 0]);
        if ($group === $pgid && $pid > 0) {
            $members[] = $pid;
        }
    }

    return $members;
}

function createOwnedFixtureWorkspace(string $fixture): string
{
    $workspace = sys_get_temp_dir().'/molly-'.$fixture.'-'.bin2hex(random_bytes(4));
    if (! @mkdir($workspace, 0700)) {
        throw new RuntimeException("Could not create an exclusive {$fixture} fixture workspace.");
    }
    $owner = lstat($workspace);
    if ($owner === false) {
        throw new RuntimeException("Could not identify the {$fixture} fixture workspace.");
    }
    test()->beforeApplicationDestroyed(static function () use ($workspace, $owner): void {
        clearstatcache(true, $workspace);
        $current = @lstat($workspace);
        if ($current !== false && ! is_link($workspace)
            && $current['dev'] === $owner['dev'] && $current['ino'] === $owner['ino']) {
            (new Filesystem)->deleteDirectory($workspace);
        }
    });

    return $workspace;
}

/**
 * Replay one simulated fixture from tests/Fixtures/hardware through Process::fake and Http::fake.
 * $commands replaces command results by pattern, and $http replaces Ollama API responses by path,
 * where null makes that endpoint refuse the connection. With $fakeHttp false the caller registers
 * the Ollama responses itself, from the returned fixture's `http` entries.
 *
 * @param  array<string, array{exit: int, stdout: string, stderr: string}|Closure>  $commands
 * @param  array<string, array{status: int, json: mixed}|null>  $http
 * @return array<string, mixed> The fixture, with {workspace} resolved.
 */
function replayHardwareFixture(string $name, array $commands = [], array $http = [], bool $fakeHttp = true): array
{
    $fixture = json_decode(File::get(__DIR__.'/Fixtures/hardware/'.$name.'.json'), true, flags: JSON_THROW_ON_ERROR);
    $workspace = createOwnedFixtureWorkspace('hardware');
    $fixture['destination'] = str_replace('{workspace}', $workspace, $fixture['destination']);
    $fixture['commands'] = array_replace($fixture['commands'], $commands);
    $fixture['http'] = array_replace(array_is_list($fixture['http'] ?? []) ? [] : $fixture['http'], $http);

    // Start from fresh fakes, so a second replay in the same test replaces the first one's commands and responses.
    ProcessFacade::swap(new ProcessFactory);
    $fakes = [];
    foreach ($fixture['commands'] + ['*' => ['exit' => 127, 'stdout' => '', 'stderr' => 'not simulated']] as $pattern => $result) {
        $fakes[$pattern] = $result instanceof Closure ? $result : ProcessFacade::result($result['stdout'], $result['stderr'], $result['exit']);
    }
    ProcessFacade::preventStrayProcesses();
    ProcessFacade::fake($fakes);

    if ($fakeHttp) {
        Http::swap(new HttpFactory(app('events')));
        Http::preventStrayRequests();
        $responses = [];
        foreach (['/api/version', '/api/tags', '/api/ps'] as $path) {
            $response = $fixture['http'][$path] ?? null;
            $responses['localhost:11434'.$path] = $response === null ? Http::failedConnection() : Http::response($response['json'], $response['status']);
        }
        Http::fake($responses);
    }
    config(['ai.providers.ollama.url' => 'http://localhost:11434']);

    return $fixture;
}

/** A command result for replayHardwareFixture() overrides. */
function commandOutput(string $stdout, int $exit = 0, string $stderr = ''): array
{
    return ['exit' => $exit, 'stdout' => $stdout, 'stderr' => $stderr];
}

function hardwareFact(array $snapshot, string $path): array
{
    return Arr::get($snapshot['facts'], $path) ?? throw new RuntimeException("Missing fact {$path}");
}

/**
 * A Laravel application in a temporary directory whose artisan boots tests/Fixtures/orb-runtime.php,
 * and Git worktrees of it under a sibling orbs/ directory, one per task. The application is also
 * the repository the Orbs may change, as in the tutorial. Setup registers each Orb in $orbs
 * (name => Ollama model) with orbs/ as its approved worktree root, and saves each task in $tasks
 * in orbs/NAME, or in the worktree that $worktrees (task => worktree) gives it. A fake Ollama lists
 * $models. Each task changes app/Flag.php, and tests/QueuedFlagTest.php checks it. Returns the
 * application root; orbs/ is beside it.
 *
 * $barrier is how many writers must be inside a model call at once before any answers. Create
 * hold in the root to make every writer wait, and remove it to let them answer. The Pest test
 * sleeps $testSleep seconds, and molly.test_timeout is $testTimeout. Create pause-placement,
 * pause-claim or pause-withdrawal in the root to make every process wait right before it places a
 * task on an Orb, claims it, or takes a place back.
 *
 * @param  array<string, string>  $orbs
 * @param  list<string>  $tasks
 * @param  list<string>|null  $models
 * @param  array<string, string>  $worktrees
 */
function orbExecutionFixture(array $orbs = ['big' => 'gpt-oss:120b-code', 'small' => 'gpt-oss:20b'], array $tasks = ['one', 'two', 'spare'], ?array $models = null, int $barrier = 1, bool $duplicate = false, int $testSleep = 0, int $testTimeout = 10, array $worktrees = []): string
{
    $base = realpath(sys_get_temp_dir()).'/molly-orb-'.bin2hex(random_bytes(8));
    $root = $base.'/app';
    $worktrees = [...array_combine($tasks, $tasks), ...$worktrees];
    foreach (['app', 'tests', 'storage/logs', 'storage/framework/views', 'bootstrap/cache'] as $path) {
        mkdir($root.'/'.$path, 0700, true);
    }
    mkdir($base.'/orbs', 0700);
    symlink(dirname(__DIR__).'/vendor', $root.'/vendor');
    file_put_contents($root.'/.gitignore', "/storage/\n/database.sqlite\n/.molly/\n");
    touch($root.'/database.sqlite');
    file_put_contents($root.'/runtime.json', json_encode([
        'models' => $models ?? array_values($orbs),
        'orbs' => $orbs,
        'tasks' => array_map(fn (string $worktree): string => $base.'/orbs/'.$worktree, $worktrees),
        'barrier' => $barrier,
        'duplicate' => $duplicate,
        'test_timeout' => $testTimeout,
    ], JSON_THROW_ON_ERROR));
    file_put_contents($root.'/artisan', '<?php define("MOLLY_ORB_TEST_ROOT", __DIR__); require '.var_export(__DIR__.'/Fixtures/orb-runtime.php', true).';');
    file_put_contents($root.'/app/Flag.php', "<?php\nreturn false;\n");
    file_put_contents($root.'/phpunit.xml', '<phpunit bootstrap="vendor/autoload.php" cacheDirectory="storage/phpunit"><testsuites><testsuite name="Flag"><directory>tests</directory></testsuite></testsuites></phpunit>');
    file_put_contents($root.'/tests/QueuedFlagTest.php', str_replace('SLOW', $testSleep > 0 ? 'sleep('.$testSleep.');' : '', <<<'PHPTEST'
<?php
final class QueuedFlagTest extends PHPUnit\Framework\TestCase
{
    public function test_flag_value(): void
    {
        SLOW
        $this->assertTrue(require dirname(__DIR__).'/app/Flag.php');
    }
}
PHPTEST));
    commitGitWorkspace($root);
    try {
        foreach (array_unique($worktrees) as $worktree) {
            (new Process(['git', '-C', $root, 'worktree', 'add', '--quiet', '-b', 'orb-'.$worktree, $base.'/orbs/'.$worktree]))->mustRun();
        }
        $setup = new Process([PHP_BINARY, $root.'/artisan', 'fixture:setup', '--no-interaction'], $root, timeout: 30);
        $setup->run();
        expect($setup->isSuccessful())->toBeTrue($setup->getOutput().$setup->getErrorOutput());
    } catch (Throwable $exception) {
        File::deleteDirectory($base);
        throw $exception;
    }

    return $root;
}

/**
 * Run an Artisan command in an orbExecutionFixture() application with --json and return the
 * exit code and the decoded document.
 *
 * @param  list<string>  $arguments
 * @return array{0: int, 1: array<string, mixed>|null, 2: Process}
 */
function orbArtisan(string $root, array $arguments, float $timeout = 60): array
{
    $process = new Process([PHP_BINARY, $root.'/artisan', ...$arguments, '--json', '--no-interaction'], $root, timeout: $timeout);
    $process->run();

    return [$process->getExitCode(), json_decode($process->getOutput(), true), $process];
}

/** Start one queue:work --once process for an Orb's queue in an orbExecutionFixture() application. */
function orbQueueWorker(string $root, string $orbId): Process
{
    $worker = new Process([PHP_BINARY, $root.'/artisan', 'queue:work', 'database', '--once', '--tries=1', '--sleep=0', '--queue=molly-orb-'.$orbId, '--no-interaction'], $root, timeout: 90);
    $worker->start();

    return $worker;
}

/**
 * The fixture's records: tasks and Orbs by name, each task's runs oldest first with decoded
 * reports, the jobs left in the queue, and the failed jobs. An Orb's holder is the name of the task
 * that holds it, or null.
 *
 * @return array{tasks: array<string, array>, runs: array<string, list<array>>, orbs: array<string, array>, jobs: int, failed: list<array>}
 */
function orbExecutionState(string $root): array
{
    $database = new PDO('sqlite:'.$root.'/database.sqlite');
    $tasks = [];
    foreach ($database->query('select * from molly_tasks')->fetchAll(PDO::FETCH_ASSOC) as $task) {
        $tasks[$task['nickname']] = $task;
    }
    $names = array_column($tasks, 'nickname', 'id');
    $runs = array_fill_keys(array_keys($tasks), []);
    foreach ($database->query('select * from molly_runs order by created_at, rowid')->fetchAll(PDO::FETCH_ASSOC) as $run) {
        $run['report'] = json_decode($run['report'], true, flags: JSON_THROW_ON_ERROR);
        $runs[$names[$run['task_id']]][] = $run;
    }
    $orbs = [];
    foreach ($database->query('select * from molly_orbs')->fetchAll(PDO::FETCH_ASSOC) as $orb) {
        $task = $tasks[$names[$orb['current_task_id']] ?? null] ?? null;
        $orbs[$orb['name']] = [...$orb, 'holder' => Orb::holds($orb['reserved_attempt'], $task['attempt_number'] ?? null, $task['status'] ?? null) ? $task['nickname'] : null];
    }

    return [
        'tasks' => $tasks,
        'runs' => $runs,
        'orbs' => $orbs,
        'jobs' => (int) $database->query('select count(*) from jobs')->fetchColumn(),
        'failed' => $database->query('select * from failed_jobs')->fetchAll(PDO::FETCH_ASSOC),
    ];
}

/** @return list<array{pid: int, model: string, configured_model: string, at: float}> each call of one fake agent the fixture recorded */
function orbModelCalls(string $root, string $file): array
{
    return is_file($root.'/'.$file)
        ? array_map(fn (string $line): array => json_decode($line, true, flags: JSON_THROW_ON_ERROR), file($root.'/'.$file, FILE_IGNORE_NEW_LINES))
        : [];
}

/** @return list<array{pid: int, model: string, configured_model: string, at: float}> each writer call the fixture recorded */
function orbGenerationCalls(string $root): array
{
    return orbModelCalls($root, 'generation-calls');
}

/**
 * Run $test in $directory with PATH set as Symfony Process reads it: getenv(), but only for
 * names in $_SERVER, and $_ENV first. All three and the directory are restored after.
 */
function inDirectoryWithPath(string $directory, string $path, Closure $test): mixed
{
    $saved = [getcwd(), getenv('PATH'), $_SERVER['PATH'] ?? null, $_ENV['PATH'] ?? null];
    putenv('PATH='.$path);
    $_SERVER['PATH'] = $_ENV['PATH'] = $path;
    chdir($directory);
    try {
        return $test();
    } finally {
        chdir($saved[0]);
        putenv('PATH='.$saved[1]);
        if ($saved[2] === null) {
            unset($_SERVER['PATH']);
        } else {
            $_SERVER['PATH'] = $saved[2];
        }
        if ($saved[3] === null) {
            unset($_ENV['PATH']);
        } else {
            $_ENV['PATH'] = $saved[3];
        }
    }
}
