<?php

use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\StartTask;
use Sifrious\Molly\Execution\Sandbox;
use Sifrious\Molly\Models\Run;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-refusal-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
    $this->docker = [];
    $this->sandbox = new Sandbox;
    (fn () => $this->available = false)->call($this->sandbox);
    app()->instance(Sandbox::class, $this->sandbox);
    config(['molly.sandbox.container' => 'molly-verifier:local', 'molly.sandbox.allow_unsafe' => false]);
});

afterEach(fn () => File::deleteDirectory($this->workspace));

/** The trial containers Molly left in storage/molly. */
function trialDirectories(): array
{
    return glob(storage_path('molly/container-check-*')) ?: [];
}

/**
 * Answer docker commands as given: `version`, `inspect` and `run` each map to a result. `run` gets the policy
 * it would mount, and the directories that exist while it runs are kept.
 */
function answerDocker(object $test, array $answers): void
{
    Process::fake(["'docker' *" => function (PendingProcess $process) use ($test, $answers) {
        $verb = $process->command[1] === 'image' ? 'inspect' : $process->command[1];
        $policy = $verb === 'run' ? json_decode(file_get_contents(end($process->command)), true) : null;
        $test->docker[] = ['verb' => $verb, 'command' => $process->command, 'policy' => $policy, 'trials' => trialDirectories(), 'modes' => array_map(fn (string $directory): int => fileperms($directory) & 0777, trialDirectories())];

        return isset($answers[$verb]) ? $answers[$verb]() : Process::result();
    }]);
}

it('asks no Docker without an image', function (bool $allowUnsafe, bool $landlock) {
    config(['molly.sandbox.container' => null, 'molly.sandbox.allow_unsafe' => $allowUnsafe]);
    (fn () => $this->available = $landlock)->call($this->sandbox);
    answerDocker($this, []);

    $this->sandbox->refuseSafeWorkflow($this->workspace);

    expect($this->docker)->toBe([]);
})->with([
    'allow_unsafe' => [true, false],
    'Landlock' => [false, true],
]);

it('refuses where nothing isolates and nobody allowed that, without asking Docker', function () {
    config(['molly.sandbox.container' => null]);
    answerDocker($this, []);

    expect(fn () => $this->sandbox->refuseSafeWorkflow($this->workspace))
        ->toThrow(RuntimeException::class, 'SANDBOX_UNAVAILABLE: Molly cannot isolate the writer and Pest verifier on this host. Do not run the safe workflow here.');
    expect($this->docker)->toBe([]);
});

it('refuses with a code of its own for each reason the container cannot run', function (array $answers, string $message, array $verbs) {
    answerDocker($this, $answers);

    expect(fn () => $this->sandbox->refuseSafeWorkflow($this->workspace))->toThrow(RuntimeException::class, $message);
    expect(array_column($this->docker, 'verb'))->toBe($verbs)
        ->and(trialDirectories())->toBe([]);
})->with([
    'Docker is stopped' => [
        ['version' => fn () => Process::result('', "Cannot connect to the Docker daemon at unix:///Users/ada/.colima/default/docker.sock. Is the docker daemon running?\nmore", 1)],
        'SANDBOX_CONTAINER_UNAVAILABLE: Docker does not answer (Cannot connect to the Docker daemon at unix:///Users/ada/.colima/default/docker.sock. Is the docker daemon running?). Start Docker, or clear MOLLY_SANDBOX_CONTAINER.',
        ['version'],
    ],
    'Docker is not installed' => [
        ['version' => fn () => Process::result('', 'sh: docker: command not found', 127)],
        'SANDBOX_CONTAINER_UNAVAILABLE: Docker does not answer (sh: docker: command not found). Start Docker, or clear MOLLY_SANDBOX_CONTAINER.',
        ['version'],
    ],
    'the image is missing' => [
        ['inspect' => fn () => Process::result('', 'Error response from daemon: No such image: molly-verifier:local', 1)],
        'SANDBOX_CONTAINER_IMAGE_MISSING: Docker has no image molly-verifier:local. Molly never pulls or builds one. Build it from the Dockerfile that ships with Molly: docker build --tag molly-verifier:local '.dirname(__DIR__, 2).'/docker/verifier',
        ['version', 'inspect'],
    ],
    'the PHP of the image is not the one of the workspace' => [
        ['run' => fn () => Process::result('', "Composer detected issues in your platform: Your Composer dependencies require a PHP version \">= 8.4.0\". You are running 8.3.6.\nmore", 1)],
        'SANDBOX_CONTAINER_UNFIT: The image molly-verifier:local cannot hold a run of this workspace: Composer detected issues in your platform: Your Composer dependencies require a PHP version ">= 8.4.0". You are running 8.3.6. more The image needs PHP with FFI, a PHP version that vendor/composer/platform_check.php accepts, and a Linux kernel with Landlock.',
        ['version', 'inspect', 'run'],
    ],
    'the image has no Landlock' => [
        ['run' => fn () => Process::result('', 'PHP Fatal error:  Uncaught RuntimeException: SANDBOX_UNAVAILABLE: Landlock is not available on this host.', 255)],
        'SANDBOX_CONTAINER_UNFIT: The image molly-verifier:local cannot hold a run of this workspace: PHP Fatal error:  Uncaught RuntimeException: SANDBOX_UNAVAILABLE: Landlock is not available on this host. The image needs PHP',
        ['version', 'inspect', 'run'],
    ],
    'PHP says it on standard output only' => [
        ['run' => fn () => Process::result("Fatal error: Composer detected issues in your platform: Your Composer dependencies require a PHP version \">= 8.4.0\". You are running 8.3.6. in /workspace/vendor/composer/platform_check.php on line 24\nmore", '', 255)],
        'SANDBOX_CONTAINER_UNFIT: The image molly-verifier:local cannot hold a run of this workspace: Fatal error: Composer detected issues in your platform: Your Composer dependencies require a PHP version ">= 8.4.0". You are running 8.3.6. in /workspace/vendor/composer/platform_check.php on line 24 more The image needs PHP',
        ['version', 'inspect', 'run'],
    ],
    'Docker does not share the folder' => [
        ['run' => fn () => Process::result('', 'docker: Error response from daemon: invalid mount config for type "bind": bind source path does not exist: /var/folders/x', 125)],
        'SANDBOX_CONTAINER_UNAVAILABLE: Docker did not start the container (docker: Error response from daemon: invalid mount config for type "bind": bind source path does not exist: /var/folders/x). Docker sees only the folders',
        ['version', 'inspect', 'run'],
    ],
]);

it('starts one trial container in a directory of its own below storage/molly, and removes the directory', function () {
    answerDocker($this, []);

    $this->sandbox->refuseSafeWorkflow($this->workspace);
    $trial = $this->docker[2];

    expect(array_column($this->docker, 'verb'))->toBe(['version', 'inspect', 'run'])
        ->and(array_slice($this->docker[0]['command'], 0, 2))->toBe(['docker', 'version'])
        ->and(array_slice($this->docker[1]['command'], 0, 3))->toBe(['docker', 'image', 'inspect'])
        ->and(end($this->docker[1]['command']))->toBe('molly-verifier:local')
        ->and($trial['policy']['command'])->toBe(['php', dirname(__DIR__, 2).'/src/Execution/check-container.php', $this->workspace])
        ->and($trial['policy']['workspace'])->toBe(realpath($this->workspace))
        ->and($trial['policy']['writable'])->toBe([])
        ->and($trial['trials'])->toHaveCount(1)
        ->and($trial['policy']['evidence'])->toBe($trial['trials'][0])
        ->and($trial['modes'])->toBe([0700])
        ->and(trialDirectories())->toBe([]);
});

it('asks Docker without starting a container when asked not to', function () {
    answerDocker($this, []);

    expect($this->sandbox->containerProblem($this->workspace, false))->toBeNull()
        ->and(array_column($this->docker, 'verb'))->toBe(['version', 'inspect']);
});

it('says the problem of the container to whoever asks, without throwing', function () {
    answerDocker($this, ['inspect' => fn () => Process::result('', 'No such image', 1)]);

    expect($this->sandbox->containerProblem($this->workspace, false))->toStartWith('SANDBOX_CONTAINER_IMAGE_MISSING: Docker has no image molly-verifier:local.');
});

it('refuses a task before its run is saved when Docker does not answer', function () {
    answerDocker($this, ['version' => fn () => Process::result('', 'Cannot connect to the Docker daemon', 1)]);
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');

    expect(fn () => app(StartTask::class)->handle($task->id))->toThrow(RuntimeException::class, 'SANDBOX_CONTAINER_UNAVAILABLE: Docker does not answer (Cannot connect to the Docker daemon).');
    expect(Run::count())->toBe(0)
        ->and($task->fresh()->status)->toBe('pending')
        ->and(trialDirectories())->toBe([]);
});
