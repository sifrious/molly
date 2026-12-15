<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Symfony\Component\Process\Process;

beforeEach(function () {
    $this->root = sys_get_temp_dir().'/molly-check-container-'.Str::uuid();
    File::ensureDirectoryExists($this->root.'/workspace/vendor/composer');
    File::ensureDirectoryExists($this->root.'/tmp');
});

afterEach(fn () => File::deleteDirectory($this->root));

/** Run check-container.php for the workspace, with TMPDIR as the sandbox sets it. */
function checkContainer(string $workspace, string $tmp): Process
{
    $process = new Process([PHP_BINARY, dirname(__DIR__, 2).'/src/Execution/check-container.php', $workspace], env: ['TMPDIR' => $tmp], timeout: 60);
    $process->run();

    return $process;
}

it('passes a workspace whose PHP version this PHP meets and writes its temp directory', function (?string $platformCheck) {
    if ($platformCheck !== null) {
        file_put_contents($this->root.'/workspace/vendor/composer/platform_check.php', $platformCheck);
    }

    $process = checkContainer($this->root.'/workspace', $this->root.'/tmp');

    expect($process->getExitCode())->toBe(0, $process->getErrorOutput())
        ->and($process->getErrorOutput())->toBe('')
        ->and(glob($this->root.'/tmp/*'))->not->toBe([]);
})->with([
    'a platform check that passes' => ["<?php\n\nif (! (PHP_VERSION_ID >= 80100)) {\n    throw new RuntimeException('Composer detected issues in your platform: too old.');\n}\n"],
    'no platform check' => [null],
]);

it('fails with the words of the platform check when the PHP of the image is not the one the workspace needs', function () {
    file_put_contents($this->root.'/workspace/vendor/composer/platform_check.php', "<?php\n\nthrow new RuntimeException('Composer detected issues in your platform: Your Composer dependencies require a PHP version \">= 9.1.0\". You are running '.PHP_VERSION.'.');\n");

    $process = checkContainer($this->root.'/workspace', $this->root.'/tmp');

    expect($process->getExitCode())->toBe(1)
        ->and($process->getErrorOutput())->toStartWith('Composer detected issues in your platform: Your Composer dependencies require a PHP version ">= 9.1.0". You are running '.PHP_VERSION.'.')
        ->and(glob($this->root.'/tmp/*'))->toBe([]);
});

it('fails when the sandbox cannot write its temp directory', function () {
    $process = checkContainer($this->root.'/workspace', $this->root.'/missing');

    expect($process->getExitCode())->toBe(1)
        ->and($process->getErrorOutput())->toBe("The sandbox cannot write its evidence directory.\n");
});
