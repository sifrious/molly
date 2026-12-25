<?php

use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CheckSandbox;
use Sifrious\Molly\Execution\Sandbox;

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-check-sandbox-'.Str::uuid();
    File::ensureDirectoryExists($this->workspace);
    $this->verbs = [];
    $this->sandbox = new Sandbox;
    (fn () => $this->available = false)->call($this->sandbox);
    app()->instance(Sandbox::class, $this->sandbox);
    config(['molly.sandbox.container' => 'molly-verifier:local', 'molly.sandbox.allow_unsafe' => false]);
});

afterEach(fn () => File::deleteDirectory($this->workspace));

/** CheckSandbox::handle, while Docker answers each verb as given. */
function checkSandboxWith(object $test, string|false $workspace, bool $start, array $answers = []): array
{
    Process::fake(["'docker' *" => function (PendingProcess $process) use ($test, $answers) {
        $verb = $process->command[1] === 'image' ? 'inspect' : $process->command[1];
        $test->verbs[] = $verb;

        return isset($answers[$verb]) ? $answers[$verb]() : Process::result();
    }]);

    return app(CheckSandbox::class)->handle($workspace, $start);
}

it('passes an image that a trial container ran in', function () {
    expect(checkSandboxWith($this, $this->workspace, true))->toBe([
        'passed' => true,
        'code' => 'sandbox_container',
        'message' => 'The writer and Pest run in a Linux container of the image molly-verifier:local, with Landlock inside. A trial container ran in it.',
    ])->and($this->verbs)->toBe(['version', 'inspect', 'run']);
});

it('starts no trial container when asked not to, or without a workspace', function (bool $start, bool $workspace) {
    expect(checkSandboxWith($this, $workspace ? $this->workspace : false, $start))->toBe([
        'passed' => null,
        'code' => 'sandbox_container_not_started',
        'message' => 'Docker has the image molly-verifier:local. Molly started no trial container here; run php artisan molly:doctor in the workspace to start one.',
    ])->and($this->verbs)->toBe(['version', 'inspect']);
})->with([
    'asked not to' => [false, true],
    'without a workspace' => [true, false],
]);

it('fails with the code before the first colon of the problem, and the problem as its message', function (array $answers, bool $start, string $code, string $message) {
    $check = checkSandboxWith($this, $this->workspace, $start, $answers);

    expect($check['passed'])->toBeFalse()
        ->and($check['code'])->toBe($code)
        ->and($check['message'])->toStartWith($message);
})->with([
    'Docker is stopped' => [['version' => fn () => Process::result('', 'Cannot connect to the Docker daemon', 1)], true, 'sandbox_container_unavailable', 'SANDBOX_CONTAINER_UNAVAILABLE: Docker does not answer (Cannot connect to the Docker daemon). Start Docker, or clear MOLLY_SANDBOX_CONTAINER.'],
    'Docker is stopped, without a trial' => [['version' => fn () => Process::result('', 'Cannot connect to the Docker daemon', 1)], false, 'sandbox_container_unavailable', 'SANDBOX_CONTAINER_UNAVAILABLE: Docker does not answer'],
    'the image is missing' => [['inspect' => fn () => Process::result('', 'No such image', 1)], true, 'sandbox_container_image_missing', 'SANDBOX_CONTAINER_IMAGE_MISSING: Docker has no image molly-verifier:local.'],
    'the image does not fit' => [['run' => fn () => Process::result('', 'Landlock is not available on this host.', 255)], true, 'sandbox_container_unfit', 'SANDBOX_CONTAINER_UNFIT: The image molly-verifier:local cannot hold a run of this workspace: Landlock is not available on this host.'],
    'Docker does not share the folder' => [['run' => fn () => Process::result('', 'docker: Error response from daemon: invalid mount config', 125)], true, 'sandbox_container_unavailable', 'SANDBOX_CONTAINER_UNAVAILABLE: Docker did not start the container (docker: Error response from daemon: invalid mount config).'],
]);

it('answers for a host without an image, and asks Docker nothing', function (bool $allowUnsafe, bool $landlock, bool $passed, string $code, string $message) {
    config(['molly.sandbox.container' => null, 'molly.sandbox.allow_unsafe' => $allowUnsafe]);
    (fn () => $this->available = $landlock)->call($this->sandbox);

    expect(checkSandboxWith($this, $this->workspace, true))->toBe(['passed' => $passed, 'code' => $code, 'message' => $message])
        ->and($this->verbs)->toBe([]);
})->with([
    'Landlock' => [false, true, true, 'sandbox_available', 'This host isolates writer and verifier processes with Landlock and a network namespace.'],
    'allow_unsafe' => [true, false, true, 'sandbox_unsafe_override', 'This host cannot isolate writer and verifier processes. molly.sandbox.allow_unsafe is enabled for local diagnostics only.'],
    'allow_unsafe next to Landlock' => [true, true, true, 'sandbox_unsafe_override', 'This host cannot isolate writer and verifier processes. molly.sandbox.allow_unsafe is enabled for local diagnostics only.'],
    'nothing' => [false, false, false, 'sandbox_unavailable', 'This host cannot supply a writer and verifier sandbox. molly:doctor refuses the safe workflow until Landlock and user/network namespaces are available, you name a Docker image in MOLLY_SANDBOX_CONTAINER, or you explicitly set molly.sandbox.allow_unsafe.'],
]);
