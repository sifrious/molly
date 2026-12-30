<?php

/*
 * bin/molly-args-matrix is acceptance check M03.6. It calls every registered molly: and clever:
 * command with an unknown option, without its required arguments, and with one argument too
 * many, and writes one args.jsonl row per call. The stub artisan below stands in for a consumer
 * application.
 */

use Symfony\Component\Process\Process;

/**
 * Each command maps to how the stub answers a call with bad arguments:
 * "rejects" exits 1 with a stderr line, "silent" exits 1 without one, "accepts" exits 0, and
 * "writes" exits 1 with a stderr line after appending to the state file.
 *
 * @param  array<string, array{behavior: string, arguments?: array<string, array{is_required: bool, is_array: bool}>}>  $commands
 * @return array{exit: int|null, rows: list<array<string, mixed>>|null, stderr: string}
 */
function argsMatrix(array $commands): array
{
    $root = dirname(__DIR__, 2);
    $scratch = sys_get_temp_dir().'/molly-args-matrix-'.bin2hex(random_bytes(4));
    mkdir($scratch, 0755, true);
    file_put_contents($scratch.'/state.sqlite', 'state');

    file_put_contents($scratch.'/artisan', '<?php
$commands = '.var_export($commands, true).';
$state = '.var_export($scratch.'/state.sqlite', true).';
$name = $argv[1];
if ($name === "list") {
    echo json_encode(["commands" => array_map(fn ($name) => ["name" => $name], [...array_keys($commands), "migrate"])]);
    exit(0);
}
if (in_array("--help", $argv, true)) {
    echo json_encode(["name" => $name, "definition" => ["arguments" => $commands[$name]["arguments"] ?? [], "options" => []]]);
    exit(0);
}
$behavior = $commands[$name]["behavior"];
if ($behavior === "accepts") {
    echo "Done.\n";
    exit(0);
}
if ($behavior === "writes") {
    file_put_contents($state, "changed", FILE_APPEND);
}
if ($behavior !== "silent") {
    fwrite(STDERR, "ARGUMENTS_INVALID: bad call to {$name}.\n");
}
exit(1);
');

    $process = new Process([
        PHP_BINARY, $root.'/bin/molly-args-matrix',
        '--artisan', $scratch.'/artisan',
        '--state', $scratch.'/state.sqlite',
        '--out', $scratch.'/args.jsonl',
    ], $root);
    $process->setTimeout(60);
    $process->run();

    try {
        return [
            'exit' => $process->getExitCode(),
            'rows' => is_file($scratch.'/args.jsonl')
                ? array_map(
                    fn (string $line): array => json_decode($line, true, flags: JSON_THROW_ON_ERROR),
                    file($scratch.'/args.jsonl', FILE_IGNORE_NEW_LINES | FILE_SKIP_EMPTY_LINES),
                )
                : null,
            'stderr' => $process->getErrorOutput(),
        ];
    } finally {
        (new Process(['rm', '-rf', $scratch]))->run();
    }
}

it('exits 0 and writes one row per bad call when every command rejects it', function (): void {
    $result = argsMatrix([
        'molly:advice' => ['behavior' => 'rejects', 'arguments' => ['task' => ['is_required' => true, 'is_array' => false]]],
        'clever:scan' => ['behavior' => 'rejects', 'arguments' => ['paths' => ['is_required' => false, 'is_array' => true]]],
    ]);

    expect($result['exit'])->toBe(0)
        ->and($result['stderr'])->toBe('')
        ->and(array_map(fn (array $row): array => [$row['command'], $row['case'], $row['arguments']], $result['rows']))->toBe([
            ['clever:scan', 'unknown_option', ['--molly-args-matrix-unknown']],
            ['molly:advice', 'unknown_option', ['--molly-args-matrix-unknown']],
            ['molly:advice', 'missing_argument', []],
            ['molly:advice', 'surplus_argument', ['molly-args-matrix-surplus', 'molly-args-matrix-surplus']],
        ])
        ->and($result['rows'][2])->toBe([
            'schema' => 'molly.args-matrix/1',
            'check' => 'M03.6',
            'command' => 'molly:advice',
            'case' => 'missing_argument',
            'arguments' => [],
            'exit_code' => 1,
            'stderr' => 'ARGUMENTS_INVALID: bad call to molly:advice.',
            'stdout_bytes' => 0,
            'state_changed' => false,
            'ok' => true,
        ]);
});

it('exits 1 when a command accepts a bad call', function (): void {
    $result = argsMatrix(['molly:tasks' => ['behavior' => 'accepts']]);

    expect($result['exit'])->toBe(1)
        ->and($result['rows'][0]['exit_code'])->toBe(0)
        ->and($result['rows'][0]['ok'])->toBeFalse()
        ->and($result['stderr'])->toContain('molly:tasks unknown_option exited 0.');
});

it('exits 1 when a command rejects a bad call without a stderr diagnostic', function (): void {
    $result = argsMatrix(['molly:tasks' => ['behavior' => 'silent']]);

    expect($result['exit'])->toBe(1)
        ->and($result['rows'][0]['exit_code'])->toBe(1)
        ->and($result['rows'][0]['ok'])->toBeFalse()
        ->and($result['stderr'])->toContain('molly:tasks unknown_option wrote nothing to stderr.');
});

it('exits 1 when a rejected call changes a state path', function (): void {
    $result = argsMatrix(['molly:tasks' => ['behavior' => 'writes']]);

    expect($result['exit'])->toBe(1)
        ->and($result['rows'][0]['state_changed'])->toBeTrue()
        ->and($result['rows'][0]['ok'])->toBeFalse()
        ->and($result['stderr'])->toContain('molly:tasks unknown_option changed a state path.');
});

it('exits 2 and writes no rows when artisan registers no molly: or clever: command', function (): void {
    $result = argsMatrix([]);

    expect($result['exit'])->toBe(2)
        ->and($result['rows'])->toBeNull();
});

it('passes for the commands this package registers', function (): void {
    $root = dirname(__DIR__, 2);
    $scratch = sys_get_temp_dir().'/molly-args-matrix-'.bin2hex(random_bytes(4));
    mkdir($scratch, 0755, true);
    touch($scratch.'/database.sqlite');
    $env = ['DB_CONNECTION' => 'sqlite', 'DB_DATABASE' => $scratch.'/database.sqlite'];
    (new Process([PHP_BINARY, $root.'/vendor/bin/testbench', 'migrate', '--force'], $root, $env))->mustRun();

    $process = new Process([
        PHP_BINARY, $root.'/bin/molly-args-matrix',
        '--artisan', $root.'/vendor/bin/testbench',
        '--state', $scratch.'/database.sqlite',
        '--out', $scratch.'/args.jsonl',
    ], $root, $env);
    $process->setTimeout(300);
    $process->run();

    try {
        $rows = collect(file($scratch.'/args.jsonl', FILE_IGNORE_NEW_LINES | FILE_SKIP_EMPTY_LINES))
            ->map(fn (string $line): array => json_decode($line, true, flags: JSON_THROW_ON_ERROR));

        expect($process->getErrorOutput())->toBe('')
            ->and($process->getExitCode())->toBe(0)
            ->and($rows->where('ok', false)->all())->toBe([])
            ->and($rows->pluck('exit_code')->unique()->values()->all())->toBe([1])
            ->and($rows->where('case', 'unknown_option')->pluck('command'))->toContain('molly:create', 'clever:scan')
            ->and($rows->where('case', 'missing_argument')->pluck('command'))->toContain('molly:advice');
    } finally {
        (new Process(['rm', '-rf', $scratch]))->run();
    }
});
