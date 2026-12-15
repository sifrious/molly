<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CheckEnvironment;
use Sifrious\Molly\Execution\Sandbox;
use Sifrious\Molly\Execution\SandboxCapability;

it('records sandbox capability on the local execution target snapshot', function () {
    $snapshot = app(SandboxCapability::class)->snapshot();

    expect($snapshot->kind->value)->toBe('local')
        ->and($snapshot->targetId)->toBe('local')
        ->and($snapshot->provider)->toBe('local')
        ->and($snapshot->toArray()['schema'])->toBe('molly.execution_target_snapshot.v1');
});

it('includes sandbox availability in doctor checks', function () {
    $checks = array_column(app(CheckEnvironment::class)->handle(__DIR__.'/../..')['checks'], null, 'name');

    expect($checks['Sandbox']['code'])->toBeIn(['sandbox_available', 'sandbox_unavailable', 'sandbox_unsafe_override']);
});

it('says whether the writer and Pest run isolated on this host, and how', function (?string $image, bool $allowUnsafe, bool $landlock, bool $sandbox, string $reason) {
    config(['molly.sandbox.container' => $image, 'molly.sandbox.allow_unsafe' => $allowUnsafe]);
    $host = new Sandbox;
    (fn () => $this->available = $landlock)->call($host);
    $capability = new SandboxCapability($host);

    $snapshot = $capability->snapshot();

    expect($capability->available())->toBe($sandbox)
        ->and($snapshot->sandbox)->toBe($sandbox)
        ->and($snapshot->capabilities)->toBe($sandbox ? ['sandbox_profile', 'workspace_mapping'] : ['workspace_mapping'])
        ->and($snapshot->selectionReason)->toBe($reason);
})->with([
    'Landlock' => [null, false, true, true, 'This host isolates writer and verifier processes with Landlock and a network namespace.'],
    'a container on a Mac' => ['molly-verifier:local', false, false, true, 'This host isolates writer and verifier processes in a Linux container of the image molly-verifier:local, with Landlock inside.'],
    'a container next to allow_unsafe' => ['molly-verifier:local', true, true, true, 'This host isolates writer and verifier processes in a Linux container of the image molly-verifier:local, with Landlock inside.'],
    'allow_unsafe on a host with Landlock' => [null, true, true, false, 'This host cannot supply a writer and verifier sandbox.'],
    'allow_unsafe on a Mac' => [null, true, false, false, 'This host cannot supply a writer and verifier sandbox.'],
    'nothing' => [null, false, false, false, 'This host cannot supply a writer and verifier sandbox.'],
]);

it('grants the verifier read access to the project that really owns the workspace vendor directory', function () {
    $root = sys_get_temp_dir().'/molly-sandbox-policy-'.Str::uuid();
    File::ensureDirectoryExists($root.'/project/vendor/bin');
    File::ensureDirectoryExists($root.'/project/tests');
    File::ensureDirectoryExists($root.'/workspace');
    File::put($root.'/project/vendor/autoload.php', '<?php');
    File::put($root.'/project/vendor/bin/pest', '<?php');
    symlink($root.'/project/vendor', $root.'/workspace/vendor');

    try {
        $method = new ReflectionMethod(Sandbox::class, 'readPaths');
        $paths = $method->invoke(app(Sandbox::class), $root.'/workspace', [PHP_BINARY, $root.'/workspace/vendor/bin/pest']);

        expect($paths)->toContain(realpath($root.'/workspace'))
            ->and($paths)->toContain(realpath($root.'/project/vendor'))
            ->and($paths)->toContain(realpath($root.'/project'))
            ->and($paths)->not->toContain(realpath($root));
    } finally {
        File::deleteDirectory($root);
    }
});
