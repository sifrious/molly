<?php

/*
 * bin/molly-help-matrix is acceptance check M01.1. It compares the molly: and clever: commands
 * named in docs/reference/commands.md with `artisan list --format=json` and runs `--help` for
 * each one. The stub artisan below stands in for a consumer application.
 */

use Symfony\Component\Process\Process;

/**
 * @param  list<string>  $documented
 * @param  list<string>  $registered
 * @param  list<string>  $brokenHelp
 * @return array{exit: int|null, matrix: array<string, mixed>|null, stderr: string}
 */
function helpMatrix(array $documented, array $registered, array $brokenHelp = []): array
{
    $root = dirname(__DIR__, 2);
    $scratch = sys_get_temp_dir().'/molly-help-matrix-'.bin2hex(random_bytes(4));
    mkdir($scratch, 0755, true);

    file_put_contents($scratch.'/commands.md', collect($documented)
        ->map(fn (string $name): string => "| `{$name} [ARG]` | Does a thing. |")
        ->prepend('Every `molly:` and `clever:` command takes `--json`. Run `mcp:start molly` for MCP.')
        ->implode("\n"));
    file_put_contents($scratch.'/artisan', '<?php
$registered = '.var_export([...$registered, 'migrate'], true).';
$broken = '.var_export($brokenHelp, true).';
if ($argv[1] === "list") {
    echo json_encode(["commands" => array_map(fn ($name) => ["name" => $name], $registered)]);
    exit(0);
}
if (! in_array($argv[1], $registered, true)) {
    fwrite(STDERR, "Command \"{$argv[1]}\" is not defined.\n");
    exit(1);
}
if (in_array($argv[1], $broken, true)) {
    fwrite(STDERR, "Target class does not exist.\n");
    exit(1);
}
echo "Usage: {$argv[1]}\n";
');

    $process = new Process([
        PHP_BINARY, $root.'/bin/molly-help-matrix',
        '--artisan', $scratch.'/artisan',
        '--reference', $scratch.'/commands.md',
        '--out', $scratch.'/help-matrix.json',
    ], $root);
    $process->setTimeout(60);
    $process->run();

    try {
        return [
            'exit' => $process->getExitCode(),
            'matrix' => is_file($scratch.'/help-matrix.json')
                ? json_decode(file_get_contents($scratch.'/help-matrix.json'), true, flags: JSON_THROW_ON_ERROR)
                : null,
            'stderr' => $process->getErrorOutput(),
        ];
    } finally {
        (new Process(['rm', '-rf', $scratch]))->run();
    }
}

it('exits 0 and writes one row per command when the reference and artisan agree', function (): void {
    $result = helpMatrix(
        ['molly:create', 'molly:project:index', 'clever:scan'],
        ['molly:create', 'molly:project:index', 'clever:scan'],
    );

    expect($result['exit'])->toBe(0)
        ->and($result['matrix']['schema'])->toBe('molly.help-matrix/1')
        ->and($result['matrix']['ok'])->toBeTrue()
        ->and($result['matrix']['documented_not_registered'])->toBe([])
        ->and($result['matrix']['registered_not_documented'])->toBe([])
        ->and($result['matrix']['commands'])->toBe([
            ['name' => 'clever:scan', 'documented' => true, 'registered' => true, 'help_exit_code' => 0],
            ['name' => 'molly:create', 'documented' => true, 'registered' => true, 'help_exit_code' => 0],
            ['name' => 'molly:project:index', 'documented' => true, 'registered' => true, 'help_exit_code' => 0],
        ]);
});

it('exits 1 when the reference names a command artisan does not register', function (): void {
    $result = helpMatrix(['molly:create', 'molly:project'], ['molly:create', 'molly:project-init']);

    expect($result['exit'])->toBe(1)
        ->and($result['matrix']['ok'])->toBeFalse()
        ->and($result['matrix']['documented_not_registered'])->toBe(['molly:project'])
        ->and($result['matrix']['registered_not_documented'])->toBe(['molly:project-init'])
        ->and($result['stderr'])->toContain('molly:project is documented but not registered');
});

it('exits 1 when --help fails for a documented command', function (): void {
    $result = helpMatrix(['molly:create', 'molly:start'], ['molly:create', 'molly:start'], ['molly:start']);

    expect($result['exit'])->toBe(1)
        ->and($result['matrix']['ok'])->toBeFalse()
        ->and($result['matrix']['commands'][1])->toBe([
            'name' => 'molly:start',
            'documented' => true,
            'registered' => true,
            'help_exit_code' => 1,
            'error' => 'Target class does not exist.',
        ])
        ->and($result['stderr'])->toContain('molly:start --help exited 1');
});

it('exits 2 and writes no matrix when the reference names no command', function (): void {
    $result = helpMatrix([], ['molly:create']);

    expect($result['exit'])->toBe(2)
        ->and($result['matrix'])->toBeNull();
});

it('passes for the commands this package registers', function (): void {
    $root = dirname(__DIR__, 2);
    $out = sys_get_temp_dir().'/molly-help-matrix-'.bin2hex(random_bytes(4)).'.json';

    $process = new Process([
        PHP_BINARY, $root.'/bin/molly-help-matrix',
        '--artisan', $root.'/vendor/bin/testbench',
        '--out', $out,
    ], $root);
    $process->setTimeout(300);
    $process->run();

    try {
        $matrix = json_decode(file_get_contents($out), true, flags: JSON_THROW_ON_ERROR);

        expect($process->getErrorOutput())->toBe('')
            ->and($process->getExitCode())->toBe(0)
            ->and($matrix['ok'])->toBeTrue()
            ->and(collect($matrix['commands'])->pluck('name'))->toContain('molly:create', 'clever:scan');
    } finally {
        @unlink($out);
    }
});
