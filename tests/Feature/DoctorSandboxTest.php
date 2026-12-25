<?php

use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CheckEnvironment;
use Sifrious\Molly\Actions\CheckSandbox;
use Sifrious\Molly\Execution\Sandbox;

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-doctor-sandbox-'.Str::uuid();
    File::ensureDirectoryExists($this->workspace);
    $this->docker = [];
    $this->sandbox = new Sandbox;
    (fn () => $this->available = false)->call($this->sandbox);
    app()->instance(Sandbox::class, $this->sandbox);
    config(['molly.sandbox.container' => 'molly-verifier:local', 'molly.sandbox.allow_unsafe' => false]);
});

afterEach(fn () => File::deleteDirectory($this->workspace));

/** The Sandbox check of doctor, while Docker answers each verb as given. */
function sandboxCheck(object $test, array $answers = [], bool $probe = true): array
{
    Process::fake(["'docker' *" => function (PendingProcess $process) use ($test, $answers) {
        $verb = $process->command[1] === 'image' ? 'inspect' : $process->command[1];
        $test->docker[] = $verb;

        return isset($answers[$verb]) ? $answers[$verb]() : Process::result();
    }]);
    $checks = array_column(app(CheckEnvironment::class)->handle($test->workspace, probeDatabaseWrite: $probe)['checks'], null, 'name');

    return $checks['Sandbox'];
}

it('passes an image that a trial container ran in', function () {
    expect(sandboxCheck($this))->toBe([
        'name' => 'Sandbox',
        'status' => 'passed',
        'code' => 'sandbox_container',
        'message' => 'The writer and Pest run in a Linux container of the image molly-verifier:local, with Landlock inside. A trial container ran in it.',
    ])->and($this->docker)->toBe(['version', 'inspect', 'run']);
});

it('starts no trial container for the readiness and status pages', function () {
    expect(sandboxCheck($this, probe: false))->toBe([
        'name' => 'Sandbox',
        'status' => 'unknown',
        'code' => 'sandbox_container_not_started',
        'message' => 'Docker has the image molly-verifier:local. Molly started no trial container here; run php artisan molly:doctor in the workspace to start one.',
    ])->and($this->docker)->toBe(['version', 'inspect']);
});

it('fails with the code and the repair of each reason the container cannot run', function (array $answers, bool $probe, string $code, string $message) {
    $check = sandboxCheck($this, $answers, $probe);

    expect($check['status'])->toBe('failed')
        ->and($check['code'])->toBe($code)
        ->and($check['message'])->toStartWith($message);
})->with([
    'Docker is stopped' => [['version' => fn () => Process::result('', 'Cannot connect to the Docker daemon', 1)], true, 'sandbox_container_unavailable', 'SANDBOX_CONTAINER_UNAVAILABLE: Docker does not answer (Cannot connect to the Docker daemon). Start Docker, or clear MOLLY_SANDBOX_CONTAINER.'],
    'Docker is stopped, on a page' => [['version' => fn () => Process::result('', 'Cannot connect to the Docker daemon', 1)], false, 'sandbox_container_unavailable', 'SANDBOX_CONTAINER_UNAVAILABLE: Docker does not answer'],
    'the image is missing' => [['inspect' => fn () => Process::result('', 'No such image', 1)], true, 'sandbox_container_image_missing', 'SANDBOX_CONTAINER_IMAGE_MISSING: Docker has no image molly-verifier:local. Molly never pulls or builds one. Build it from the Dockerfile that ships with Molly: docker build --tag molly-verifier:local '.dirname(__DIR__, 2).'/docker/verifier'],
    'the image does not fit' => [['run' => fn () => Process::result('', 'Composer detected issues in your platform: Your Composer dependencies require a PHP version ">= 8.4.0".', 1)], true, 'sandbox_container_unfit', 'SANDBOX_CONTAINER_UNFIT: The image molly-verifier:local cannot hold a run of this workspace: Composer detected issues in your platform: Your Composer dependencies require a PHP version ">= 8.4.0". The image needs PHP with FFI'],
    'Docker does not share the folder' => [['run' => fn () => Process::result('', 'docker: Error response from daemon: invalid mount config', 125)], true, 'sandbox_container_unavailable', 'SANDBOX_CONTAINER_UNAVAILABLE: Docker did not start the container (docker: Error response from daemon: invalid mount config).'],
]);

it('says how to repair an image that does not fit', function () {
    $check = sandboxCheck($this, ['run' => fn () => Process::result('', 'Landlock is not available on this host.', 255)]);

    expect($check['message'])->toEndWith('Build it with the PHP version of the workspace, for example: docker build --build-arg PHP=8.4 --tag molly-verifier:local '.dirname(__DIR__, 2).'/docker/verifier');
});

it('keeps the checks of a host without an image', function (bool $allowUnsafe, bool $landlock, string $status, string $code, string $message) {
    config(['molly.sandbox.container' => null, 'molly.sandbox.allow_unsafe' => $allowUnsafe]);
    (fn () => $this->available = $landlock)->call($this->sandbox);

    expect(sandboxCheck($this))->toBe(['name' => 'Sandbox', 'status' => $status, 'code' => $code, 'message' => $message])
        ->and($this->docker)->toBe([]);
})->with([
    'Landlock' => [false, true, 'passed', 'sandbox_available', 'This host isolates writer and verifier processes with Landlock and a network namespace.'],
    'allow_unsafe' => [true, false, 'passed', 'sandbox_unsafe_override', 'This host cannot isolate writer and verifier processes. molly.sandbox.allow_unsafe is enabled for local diagnostics only.'],
    'allow_unsafe next to Landlock' => [true, true, 'passed', 'sandbox_unsafe_override', 'This host cannot isolate writer and verifier processes. molly.sandbox.allow_unsafe is enabled for local diagnostics only.'],
    'nothing' => [false, false, 'failed', 'sandbox_unavailable', 'This host cannot supply a writer and verifier sandbox. molly:doctor refuses the safe workflow until Landlock and user/network namespaces are available, you name a Docker image in MOLLY_SANDBOX_CONTAINER, or you explicitly set molly.sandbox.allow_unsafe.'],
]);

it('starts no trial container for a workspace that is not there', function () {
    File::deleteDirectory($this->workspace);

    expect(sandboxCheck($this)['code'])->toBe('sandbox_container_not_started')
        ->and($this->docker)->toBe(['version', 'inspect']);
});

it('takes its Sandbox check from CheckSandbox, with the real path of the workspace and the probe', function (bool $probe, string $message) {
    app()->instance(CheckSandbox::class, new class(app(Sandbox::class)) extends CheckSandbox
    {
        public function handle(string|false $workspace, bool $startContainer): array
        {
            return ['passed' => null, 'code' => 'from_check_sandbox', 'message' => $workspace.($startContainer ? ' with a trial' : ' without a trial')];
        }
    });

    expect(sandboxCheck($this, probe: $probe))->toBe(['name' => 'Sandbox', 'status' => 'unknown', 'code' => 'from_check_sandbox', 'message' => realpath($this->workspace).$message])
        ->and($this->docker)->toBe([]);
})->with([
    'doctor' => [true, ' with a trial'],
    'the readiness and status pages' => [false, ' without a trial'],
]);
