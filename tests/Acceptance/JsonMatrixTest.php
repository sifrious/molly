<?php

/*
 * bin/molly-json-matrix is acceptance check M05.4. It calls every registered molly: and clever:
 * command with --json and an unknown option, calls each command line in the calls file, and
 * writes schemas.json with one row per call. The stub artisan below stands in for a consumer
 * application.
 */

use Symfony\Component\Process\Process;

const ERROR_DOCUMENT = '{"status":"error","error":"ARGUMENTS_INVALID: bad call."}';

/**
 * Each command maps to what the stub prints on stdout: "invalid" for a call with an unknown
 * option and "stdout" for any other call. A command with "json" => false does not define --json.
 *
 * @param  array<string, array{json?: bool, invalid?: string, stdout?: string}>  $commands
 * @param  list<array{command: string, arguments: list<string>, keys: list<string>}>  $calls
 * @return array{exit: int|null, matrix: array<string, mixed>|null, stderr: string}
 */
function jsonMatrix(array $commands, array $calls = []): array
{
    $root = dirname(__DIR__, 2);
    $scratch = sys_get_temp_dir().'/molly-json-matrix-'.bin2hex(random_bytes(4));
    mkdir($scratch, 0755, true);
    file_put_contents($scratch.'/calls.json', json_encode(['calls' => $calls]));

    file_put_contents($scratch.'/artisan', '<?php
$commands = '.var_export($commands, true).';
$name = $argv[1];
if ($name === "list") {
    echo json_encode(["commands" => array_map(fn ($name) => ["name" => $name], [...array_keys($commands), "migrate"])]);
    exit(0);
}
$command = $commands[$name] ?? [];
if (in_array("--help", $argv, true)) {
    echo json_encode(["name" => $name, "definition" => ["arguments" => [], "options" => ($command["json"] ?? true) ? ["json" => ["name" => "--json"]] : ["help" => ["name" => "--help"]]]]);
    exit(0);
}
if (in_array("--molly-json-matrix-unknown", $argv, true)) {
    echo $command["invalid"] ?? '.var_export(ERROR_DOCUMENT, true).';
    fwrite(STDERR, "ARGUMENTS_INVALID: bad call to {$name}.\n");
    exit(1);
}
echo $command["stdout"] ?? "";
exit(0);
');

    $process = new Process([
        PHP_BINARY, $root.'/bin/molly-json-matrix',
        '--artisan', $scratch.'/artisan',
        '--calls', $scratch.'/calls.json',
        '--out', $scratch.'/schemas.json',
    ], $root);
    $process->setTimeout(60);
    $process->run();

    try {
        return [
            'exit' => $process->getExitCode(),
            'matrix' => is_file($scratch.'/schemas.json')
                ? json_decode((string) file_get_contents($scratch.'/schemas.json'), true, flags: JSON_THROW_ON_ERROR)
                : null,
            'stderr' => $process->getErrorOutput(),
        ];
    } finally {
        (new Process(['rm', '-rf', $scratch]))->run();
    }
}

it('exits 0 and writes one row per call when every document parses and has its keys', function (): void {
    $status = '{"workspace":"/app","tasks":{"scope":"all","running":[]}}';
    $result = jsonMatrix(
        ['molly:status' => ['stdout' => $status], 'clever:scan' => [], 'molly:check' => ['json' => false]],
        [['command' => 'molly:status', 'arguments' => ['--workspace=/app'], 'keys' => ['workspace', 'tasks.scope']]],
    );

    expect($result['exit'])->toBe(0)
        ->and($result['stderr'])->toBe('')
        ->and($result['matrix']['schema'])->toBe('molly.json-matrix/1')
        ->and($result['matrix']['check'])->toBe('M05.4')
        ->and($result['matrix']['ok'])->toBeTrue()
        ->and($result['matrix']['without_json'])->toBe(['molly:check'])
        ->and(array_map(fn (array $row): array => [$row['command'], $row['case']], $result['matrix']['rows']))->toBe([
            ['clever:scan', 'invalid_arguments'],
            ['molly:status', 'invalid_arguments'],
            ['molly:status', 'documented'],
        ])
        ->and($result['matrix']['rows'][0])->toBe([
            'command' => 'clever:scan',
            'case' => 'invalid_arguments',
            'arguments' => ['--json', '--molly-json-matrix-unknown'],
            'exit_code' => 1,
            'stdout_bytes' => strlen(ERROR_DOCUMENT),
            'stdout_sha256' => hash('sha256', ERROR_DOCUMENT),
            'json' => true,
            'keys' => ['error', 'status'],
            'documented_keys' => ['status', 'error'],
            'missing_keys' => [],
            'stderr' => 'ARGUMENTS_INVALID: bad call to clever:scan.',
            'ok' => true,
        ])
        ->and($result['matrix']['rows'][2]['arguments'])->toBe(['--workspace=/app', '--json'])
        ->and($result['matrix']['rows'][2]['keys'])->toBe(['tasks', 'workspace'])
        ->and($result['matrix']['rows'][2]['ok'])->toBeTrue();
});

it('exits 1 when stdout holds anything besides one JSON object', function (string $stdout): void {
    $result = jsonMatrix(['molly:tasks' => ['invalid' => $stdout]]);

    expect($result['exit'])->toBe(1)
        ->and($result['matrix']['ok'])->toBeFalse()
        ->and($result['matrix']['rows'][0]['json'])->toBeFalse()
        ->and($result['matrix']['rows'][0]['ok'])->toBeFalse()
        ->and($result['stderr'])->toContain('molly:tasks invalid_arguments did not print one JSON object on stdout.');
})->with([
    'a line before the document' => "Loading.\n".ERROR_DOCUMENT,
    'two documents' => ERROR_DOCUMENT."\n".ERROR_DOCUMENT,
    'a list' => '["error"]',
    'nothing' => '',
]);

it('exits 1 when a document lacks a documented key', function (): void {
    $result = jsonMatrix(
        ['molly:status' => ['stdout' => '{"workspace":"/app","tasks":{"running":[]}}']],
        [['command' => 'molly:status', 'arguments' => [], 'keys' => ['workspace', 'tasks.scope', 'config']]],
    );

    expect($result['exit'])->toBe(1)
        ->and($result['matrix']['rows'][1]['json'])->toBeTrue()
        ->and($result['matrix']['rows'][1]['missing_keys'])->toBe(['tasks.scope', 'config'])
        ->and($result['matrix']['rows'][1]['ok'])->toBeFalse()
        ->and($result['stderr'])->toContain('molly:status documented lacks tasks.scope, config.');
});

it('exits 1 when a command other than molly:check does not define --json', function (): void {
    $result = jsonMatrix(['molly:tasks' => ['json' => false], 'molly:task' => []]);

    expect($result['exit'])->toBe(1)
        ->and($result['matrix']['without_json'])->toBe(['molly:tasks'])
        ->and(array_column($result['matrix']['rows'], 'command'))->toBe(['molly:task'])
        ->and($result['stderr'])->toContain('molly:tasks does not define --json.');
});

it('exits 2 and writes nothing when artisan registers no molly: or clever: command', function (): void {
    $result = jsonMatrix([]);

    expect($result['exit'])->toBe(2)
        ->and($result['matrix'])->toBeNull();
});

it('passes for the commands this package registers and the documented calls', function (): void {
    $root = dirname(__DIR__, 2);
    $scratch = sys_get_temp_dir().'/molly-json-matrix-'.bin2hex(random_bytes(4));
    mkdir($scratch, 0755, true);
    touch($scratch.'/database.sqlite');
    $env = ['DB_CONNECTION' => 'sqlite', 'DB_DATABASE' => $scratch.'/database.sqlite'];
    (new Process([PHP_BINARY, $root.'/vendor/bin/testbench', 'migrate', '--force'], $root, $env))->mustRun();

    $process = new Process([
        PHP_BINARY, $root.'/bin/molly-json-matrix',
        '--artisan', $root.'/vendor/bin/testbench',
        '--out', $scratch.'/schemas.json',
    ], $root, $env);
    $process->setTimeout(300);
    $process->run();

    try {
        $matrix = json_decode((string) file_get_contents($scratch.'/schemas.json'), true, flags: JSON_THROW_ON_ERROR);
        $rows = collect($matrix['rows']);

        expect($process->getErrorOutput())->toBe('')
            ->and($process->getExitCode())->toBe(0)
            ->and($matrix['without_json'])->toBe(['molly:check'])
            ->and($rows->where('ok', false)->all())->toBe([])
            ->and($rows->where('case', 'invalid_arguments')->pluck('command'))->toContain('molly:create', 'molly:run', 'clever:scan')
            ->and($rows->where('case', 'documented')->pluck('command')->unique()->values()->all())
            ->toBe(['molly:status', 'molly:worker', 'molly:settings', 'molly:providers']);
    } finally {
        (new Process(['rm', '-rf', $scratch]))->run();
    }
});
