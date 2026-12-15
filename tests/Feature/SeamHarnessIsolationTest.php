<?php

use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Sifrious\Molly\Actions\CreatePlan;
use Sifrious\Molly\Actions\CreateSeamPlan;
use Sifrious\Molly\Actions\ExecuteSeamStep;
use Sifrious\Molly\Actions\RequestSeamStep;
use Sifrious\Molly\Actions\WriteSeamTests;
use Sifrious\Molly\Execution\Sandbox;
use Sifrious\Molly\Models\SeamRevision;

require_once __DIR__.'/../Support/SeamFixtures.php';

beforeEach(function () {
    $this->seamWorkspace = seamApplicationFixture();
    $plan = app(CreatePlan::class)->handle('Verify readiness through the registered controller.', false);
    $revision = app(CreateSeamPlan::class)->handle($plan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract());
    $this->revision = app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    $this->docker = [];
    Process::fake(["'docker' *" => function (PendingProcess $process) {
        $this->docker[] = $process->command;

        return Process::result('', 'Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?', 1);
    }]);
});

afterEach(fn () => File::deleteDirectory($this->seamWorkspace));

function harnessOn(SeamRevision $revision, bool $landlock): array
{
    $sandbox = new Sandbox;
    (fn () => $this->available = $landlock)->call($sandbox);
    app()->instance(Sandbox::class, $sandbox);
    $run = app(RequestSeamStep::class)->handle($revision->id, $revision->digest, 'harness', 'harness', 'verifier', false);

    return app(ExecuteSeamStep::class)->handle($run->id)->report['step_result'];
}

it('checks the syntax of the test on this computer and records it as run without isolation', function (?string $image, bool $allowUnsafe, bool $landlock) {
    config(['molly.sandbox.container' => $image, 'molly.sandbox.allow_unsafe' => $allowUnsafe]);

    $result = harnessOn($this->revision, $landlock);

    expect($result['state'])->toBe('PASS')
        ->and($result['observed']['isolation'])->toBe('none')
        ->and($result['observed'])->not->toHaveKey('sandbox')
        ->and($result['observed']['command'][0])->toBe(PHP_BINARY)
        ->and($this->docker)->toBe([]);
})->with([
    'an image, while Docker does not answer' => ['molly-verifier:local', false, false],
    'Landlock' => [null, false, true],
    'allow_unsafe' => [null, true, false],
]);

it('refuses where nothing would isolate the later steps', function () {
    config(['molly.sandbox.container' => null, 'molly.sandbox.allow_unsafe' => false]);

    $result = harnessOn($this->revision, false);

    expect($result['state'])->toBe('NOT_RUN')
        ->and($result['observed'])->toBe([])
        ->and($result['error']['message'])->toBe('ENVIRONMENT_UNAVAILABLE: SANDBOX_UNAVAILABLE: Molly cannot isolate the writer and Pest verifier on this host. Do not run the safe workflow here.')
        ->and($this->docker)->toBe([]);
});
