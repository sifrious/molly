<?php

use Illuminate\Filesystem\Filesystem;
use Symfony\Component\Process\Process;

function docsCheck(string ...$arguments): Process
{
    $process = new Process(['python3', dirname(__DIR__, 2).'/bin/molly-docs-check', ...$arguments]);
    $process->run();

    return $process;
}

it('passes the documentation check with the Orb tutorial required and no Orb requirement open', function () {
    $check = docsCheck();
    $source = file_get_contents(dirname(__DIR__, 2).'/bin/molly-docs-check');

    expect($check->getExitCode())->toBe(0, $check->getOutput().$check->getErrorOutput())
        ->and($check->getOutput())->toContain('required alpha docs.')
        ->and($check->getOutput())->not->toContain('open alpha requirement: Local and Orb execution targeting')
        ->and($source)->toContain("'Local and Orb execution targeting': 'docs/execution-targets.md#run-tasks-on-two-local-orbs'");
});

it('blocks a release exactly when an alpha requirement is open', function () {
    $open = substr_count(docsCheck()->getOutput(), 'open alpha requirement:');
    $release = docsCheck('--release');

    expect($release->getExitCode())->toBe($open > 0 ? 1 : 0, $release->getOutput())
        ->and($release->getOutput())->toContain($open > 0 ? "Release blocked: {$open} alpha requirement(s) open." : 'required alpha docs.');
});

function docsCheckFixture(array $files): Process
{
    $root = sys_get_temp_dir().'/molly-docs-check-'.bin2hex(random_bytes(6));

    foreach ($files as $path => $contents) {
        @mkdir(dirname("{$root}/{$path}"), 0777, true);
        file_put_contents("{$root}/{$path}", $contents);
    }

    $check = docsCheck('--root', $root);

    (new Filesystem)->deleteDirectory($root);

    return $check;
}

it('fails when a relative source reference or heading anchor does not resolve', function () {
    $check = docsCheckFixture([
        'README.md' => "# Molly\n\n[Guide](docs/guide.md#setup) [Gone](src/Gone.php) [Anchor](docs/guide.md#absent)\n",
        'docs/guide.md' => "# Guide\n\n## Setup\n\n[Source](../src/Kept.php) [Lost](../src/Lost.php)\n",
        'src/Kept.php' => "<?php\n",
    ]);

    expect($check->getExitCode())->toBe(1)
        ->and($check->getOutput())->toContain('README.md: missing target: src/Gone.php')
        ->and($check->getOutput())->toContain('README.md: missing heading: docs/guide.md#absent')
        ->and($check->getOutput())->toContain('docs/guide.md: missing target: ../src/Lost.php')
        ->and($check->getOutput())->not->toContain('docs/guide.md#setup')
        ->and($check->getOutput())->not->toContain('Kept.php');
});

it('resolves a link with a leading slash from the repository root', function () {
    $check = docsCheckFixture([
        'README.md' => "# Molly\n",
        'docs/guide.md' => "[Source](/src/Kept.php) [Lost](/src/Lost.php)\n",
        'src/Kept.php' => "<?php\n",
    ]);

    expect($check->getOutput())->toContain('docs/guide.md: missing target: /src/Lost.php')
        ->and($check->getOutput())->not->toContain('Kept.php');
});

it('fails when a link resolves outside the repository', function () {
    $check = docsCheckFixture([
        'README.md' => "# Molly\n\n[Outside](../)\n",
    ]);

    expect($check->getExitCode())->toBe(1)
        ->and($check->getOutput())->toContain('README.md: outside repository: ../');
});
