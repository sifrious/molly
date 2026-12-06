<?php

use Symfony\Component\Process\Process;

/*
 * docs/native-workspace/parity-ledger.json records what Molly, Bloom, Rex and Solo each offer
 * for the capabilities MME-9403 names. These tests hold the ledger to its own rule: every cell
 * names sources, every cited path and absence holds at the pinned commit in a local checkout,
 * and no capability claims parity without a receipt for an executed check.
 */

function parityLedgerRoot(): string
{
    return dirname(__DIR__, 2);
}

/** @return array<string, mixed> */
function parityLedger(): array
{
    return json_decode(file_get_contents(parityLedgerRoot().'/docs/native-workspace/parity-ledger.json'), true, 512, JSON_THROW_ON_ERROR);
}

function parityLedgerGit(string $checkout, string ...$arguments): Process
{
    $process = new Process(['git', '-C', $checkout, ...$arguments]);
    $process->run();

    return $process;
}

/**
 * Every rule the ledger breaks, one line each. Git citations are checked only for the
 * repositories in $checkouts, so a run without a Bloom checkout still checks the rest.
 *
 * @param  array<string, mixed>  $ledger
 * @param  array<string, string>  $checkouts  repository => local checkout
 * @return list<string>
 */
function parityLedgerProblems(array $ledger, array $checkouts): array
{
    $problems = [];
    foreach ($ledger['pins'] ?? [] as $repository => $pin) {
        if (! preg_match('/^[0-9a-f]{40}$/', (string) ($pin['commit'] ?? '')) || ! preg_match('/^(self|env:[A-Z_]+)$/', (string) ($pin['checkout'] ?? ''))) {
            $problems[] = "pin {$repository} needs a 40-character commit and a checkout of self or env:NAME";
        }
    }

    if (array_column($ledger['products'] ?? [], 'id') !== ['molly', 'bloom', 'rex', 'solo']) {
        $problems[] = 'products must be molly, bloom, rex and solo, in that order';
    }
    foreach ($ledger['products'] ?? [] as $product) {
        array_push($problems, ...parityLedgerProductProblems($ledger, $product, $checkouts));
    }

    $ids = ['pty', 'process_supervision', 'attach', 'project_services', 'scratchpad', 'coordination', 'status_restart_protocol', 'persistent_sessions', 'remote_access', 'worktree_lock', 'sandbox'];
    if (array_column($ledger['capabilities'] ?? [], 'id') !== $ids) {
        $problems[] = 'capabilities must be '.implode(', ', $ids).', in that order';
    }
    foreach ($ledger['capabilities'] ?? [] as $capability) {
        array_push($problems, ...parityLedgerCapabilityProblems($ledger, $capability, $checkouts));
    }

    return $problems;
}

/**
 * @param  array<string, mixed>  $ledger
 * @param  array<string, mixed>  $product
 * @param  array<string, string>  $checkouts
 * @return list<string>
 */
function parityLedgerProductProblems(array $ledger, array $product, array $checkouts): array
{
    $id = (string) ($product['id'] ?? '?');
    $problems = [];
    if (trim((string) ($product['license'] ?? '')) === '' || trim((string) ($product['public_contract'] ?? '')) === '') {
        $problems[] = "{$id} needs a license and a public contract";
    }
    if (($product['license'] ?? '') === 'unknown' && trim((string) ($product['license_gap'] ?? '')) === '') {
        $problems[] = "{$id} has an unknown license without a license gap";
    }

    return [
        ...$problems,
        ...parityLedgerSourceProblems($ledger, "{$id} license", $product['license_sources'] ?? null, $checkouts),
        ...parityLedgerSourceProblems($ledger, "{$id} contract", $product['contract_sources'] ?? null, $checkouts),
    ];
}

/**
 * @param  array<string, mixed>  $ledger
 * @param  array<string, mixed>  $capability
 * @param  array<string, string>  $checkouts
 * @return list<string>
 */
function parityLedgerCapabilityProblems(array $ledger, array $capability, array $checkouts): array
{
    $id = (string) ($capability['id'] ?? '?');
    $problems = trim((string) ($capability['question'] ?? '')) === '' ? ["{$id} asks no question"] : [];
    if (array_keys($capability['cells'] ?? []) !== ['molly', 'bloom', 'rex', 'solo']) {
        $problems[] = "{$id} needs one cell for each of molly, bloom, rex and solo";
    }

    foreach ($capability['cells'] ?? [] as $product => $cell) {
        $where = "{$id}/{$product}";
        $status = $cell['status'] ?? null;
        if (! in_array($status, ['exists', 'missing', 'unknown'], true)) {
            $problems[] = "{$where} has status ".json_encode($status).'; use exists, missing or unknown';
        } elseif ($status === 'unknown' && trim((string) ($cell['evidence_gap'] ?? '')) === '') {
            $problems[] = "{$where} is unknown without an evidence gap";
        } elseif ($status !== 'unknown' && trim((string) ($cell['scope'] ?? '')) === '') {
            $problems[] = "{$where} is {$status} without a scope";
        }
        array_push($problems, ...parityLedgerSourceProblems($ledger, $where, $cell['sources'] ?? null, $checkouts));
        array_push($problems, ...parityLedgerTestProblems($ledger, $where, $cell['tests'] ?? [], $checkouts));
    }

    return [...$problems, ...parityLedgerParityProblems($ledger, $id, $capability['parity'] ?? null, $checkouts)];
}

/**
 * @param  array<string, mixed>  $ledger
 * @param  array<string, string>  $checkouts
 * @return list<string>
 */
function parityLedgerSourceProblems(array $ledger, string $where, mixed $sources, array $checkouts): array
{
    if (! is_array($sources) || $sources === []) {
        return ["{$where} names no source"];
    }

    $problems = [];
    foreach ($sources as $source) {
        $kind = $source['kind'] ?? null;
        $required = match ($kind) {
            'git' => ['repository', 'path', 'reading'],
            'git_absent' => ['repository', 'pathspec', 'pattern', 'reading'],
            'doc' => ['url', 'retrieved_on', 'reading'],
            'installed' => ['path', 'command', 'reading'],
            default => null,
        };
        if ($required === null) {
            $problems[] = "{$where} cites a source of unknown kind ".json_encode($kind);

            continue;
        }
        foreach ($required as $field) {
            if (trim((string) ($source[$field] ?? '')) === '') {
                $problems[] = "{$where} cites a {$kind} source without {$field}";

                continue 2;
            }
        }
        $problem = parityLedgerSourceProblem($ledger, $source, $checkouts);
        if ($problem !== null) {
            $problems[] = "{$where}: {$problem}";
        }
    }

    return $problems;
}

/**
 * @param  array<string, mixed>  $ledger
 * @param  array<string, mixed>  $source
 * @param  array<string, string>  $checkouts
 */
function parityLedgerSourceProblem(array $ledger, array $source, array $checkouts): ?string
{
    if ($source['kind'] === 'doc') {
        return str_starts_with($source['url'], 'https://') && preg_match('/^\d{4}-\d{2}-\d{2}$/', $source['retrieved_on']) && $source['retrieved_on'] <= $ledger['observed_on']
            ? null : "{$source['url']} needs an https URL and a retrieval date on or before observed_on";
    }
    if ($source['kind'] === 'installed') {
        return str_starts_with($source['path'], '/') ? null : "installed path {$source['path']} is not absolute";
    }

    $repository = $source['repository'];
    $commit = $ledger['pins'][$repository]['commit'] ?? null;
    if ($commit === null) {
        return "{$repository} has no pin";
    }
    $at = $repository.'@'.substr($commit, 0, 8);
    if (! isset($checkouts[$repository])) {
        return null;
    }
    if ($source['kind'] === 'git') {
        $path = $source['path'];
        if (str_starts_with($path, '/') || in_array('..', explode('/', $path), true)) {
            return "{$path} is not a path inside {$repository}";
        }

        return parityLedgerGit($checkouts[$repository], 'cat-file', '-e', "{$commit}:{$path}")->isSuccessful() ? null : "{$path} does not exist at {$at}";
    }

    $grep = parityLedgerGit($checkouts[$repository], 'grep', '-I', '-i', '-q', '-E', '-e', $source['pattern'], $commit, '--', $source['pathspec']);

    return match ($grep->getExitCode()) {
        1 => null,
        0 => "/{$source['pattern']}/ matches in {$source['pathspec']} at {$at}, so the cited absence does not hold",
        default => "git grep for /{$source['pattern']}/ failed at {$at}: ".trim($grep->getErrorOutput()),
    };
}

/**
 * @param  array<string, mixed>  $ledger
 * @param  array<string, string>  $checkouts
 * @return list<string>
 */
function parityLedgerTestProblems(array $ledger, string $where, mixed $tests, array $checkouts): array
{
    if (! is_array($tests)) {
        return ["{$where} lists tests that are not a list"];
    }

    $problems = [];
    $commit = $ledger['pins']['sifrious/molly']['commit'] ?? '';
    foreach ($tests as $test) {
        $file = (string) ($test['file'] ?? '');
        $name = (string) ($test['name'] ?? '');
        if ($file === '' || $name === '') {
            $problems[] = "{$where} cites a test without a file and a name";
        } elseif (isset($checkouts['sifrious/molly'])) {
            $show = parityLedgerGit($checkouts['sifrious/molly'], 'show', "{$commit}:{$file}");
            if (! str_contains($show->getOutput(), "it('{$name}'") && ! str_contains($show->getOutput(), "test('{$name}'")) {
                $problems[] = "{$where} cites \"{$name}\", which is not in {$file} at sifrious/molly@".substr($commit, 0, 8);
            }
        }
    }

    return $problems;
}

/**
 * @param  array<string, mixed>  $ledger
 * @param  array<string, string>  $checkouts
 * @return list<string>
 */
function parityLedgerParityProblems(array $ledger, string $id, mixed $parity, array $checkouts): array
{
    $status = is_array($parity) ? ($parity['status'] ?? null) : null;
    if (! in_array($status, ['not_claimed', 'claimed'], true)) {
        return ["{$id}: parity status must be not_claimed or claimed"];
    }
    $receipts = $parity['receipts'] ?? null;
    if ($status === 'not_claimed') {
        return is_array($receipts) ? [] : ["{$id}: parity receipts must be a list"];
    }
    if (! is_array($receipts) || $receipts === []) {
        return ["{$id}: parity is claimed without a receipt"];
    }

    $problems = [];
    foreach ($receipts as $receipt) {
        $fields = array_map(fn (string $field): string => trim((string) ($receipt[$field] ?? '')), ['command', 'revision', 'output', 'output_sha256']);
        if (in_array('', $fields, true) || ($receipt['exit_code'] ?? null) !== 0
            || ! in_array($receipt['platform'] ?? null, ['darwin', 'linux'], true) || ! preg_match('/^\d{4}-\d{2}-\d{2}$/', (string) ($receipt['executed_on'] ?? ''))) {
            $problems[] = "{$id}: a parity receipt needs command, revision, output, output_sha256, exit_code 0, platform darwin or linux, and executed_on";

            continue;
        }
        if (isset($checkouts['sifrious/molly'])) {
            $output = parityLedgerGit($checkouts['sifrious/molly'], 'show', "{$receipt['revision']}:{$receipt['output']}");
            if (! $output->isSuccessful() || hash('sha256', $output->getOutput()) !== $receipt['output_sha256']) {
                $problems[] = "{$id}: the receipt output {$receipt['output']} at {$receipt['revision']} is missing or its digest differs from output_sha256";
            }
        }
    }

    return $problems;
}

/**
 * Where each pinned repository is checked out here: this repository for self, the named
 * environment variable for env:NAME, or nothing when that variable is unset.
 *
 * @param  array<string, mixed>  $ledger
 * @return array<string, string>
 */
function parityLedgerCheckouts(array $ledger): array
{
    $checkouts = [];
    foreach ($ledger['pins'] as $repository => $pin) {
        $path = $pin['checkout'] === 'self' ? parityLedgerRoot() : getenv(substr($pin['checkout'], 4));
        if (is_string($path) && $path !== '') {
            $checkouts[$repository] = $path;
        }
    }

    return $checkouts;
}

it('lists each capability the ticket names, with one cell for Molly, Bloom, Rex and Solo', function (): void {
    $ledger = parityLedger();

    expect(array_column($ledger['capabilities'], 'id'))->toBe(['pty', 'process_supervision', 'attach', 'project_services', 'scratchpad', 'coordination', 'status_restart_protocol', 'persistent_sessions', 'remote_access', 'worktree_lock', 'sandbox'])
        ->and(array_column($ledger['products'], 'id'))->toBe(['molly', 'bloom', 'rex', 'solo'])
        ->and(array_map(fn (array $capability): array => array_keys($capability['cells']), $ledger['capabilities']))
        ->each->toBe(['molly', 'bloom', 'rex', 'solo']);
});

it('keeps every rule and holds each Molly path, absence and test at the pinned commit', function (): void {
    $ledger = parityLedger();

    expect(parityLedgerProblems($ledger, ['sifrious/molly' => parityLedgerRoot()]))->toBe([]);
});

it('holds each Bloom path and absence at the pinned commit in the BLOOM_ROOT checkout', function (): void {
    $ledger = parityLedger();
    $checkouts = parityLedgerCheckouts($ledger);
    if (! isset($checkouts['sifrious/bloom'])) {
        $this->markTestSkipped('Set BLOOM_ROOT to a Bloom checkout that contains commit '.$ledger['pins']['sifrious/bloom']['commit'].' to check the Bloom citations.');
    }

    expect(parityLedgerProblems($ledger, $checkouts))->toBe([]);
});

it('is stored as canonical JSON, so the same ledger always has the same bytes', function (): void {
    $path = parityLedgerRoot().'/docs/native-workspace/parity-ledger.json';
    $canonical = json_encode(parityLedger(), JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n";

    expect(file_get_contents($path))->toBe($canonical);
});

it('reports a ledger that breaks a rule', function (Closure $break, string $problem): void {
    $problems = parityLedgerProblems($break(parityLedger()), ['sifrious/molly' => parityLedgerRoot()]);

    expect(implode("\n", $problems))->toContain($problem);
})->with([
    'parity claimed without a receipt' => [function (array $ledger): array {
        $ledger['capabilities'][0]['parity']['status'] = 'claimed';

        return $ledger;
    }, 'pty: parity is claimed without a receipt'],
    'a receipt whose output digest differs' => [function (array $ledger): array {
        $ledger['capabilities'][1]['parity'] = ['status' => 'claimed', 'receipts' => [[
            'command' => 'vendor/bin/pest', 'exit_code' => 0, 'platform' => 'darwin', 'executed_on' => '2026-12-05',
            'revision' => $ledger['pins']['sifrious/molly']['commit'], 'output' => 'composer.json', 'output_sha256' => str_repeat('0', 64),
        ]]];

        return $ledger;
    }, 'process_supervision: the receipt output composer.json'],
    'a cell without sources' => [function (array $ledger): array {
        $ledger['capabilities'][2]['cells']['solo']['sources'] = [];

        return $ledger;
    }, 'attach/solo names no source'],
    'an unknown cell without an evidence gap' => [function (array $ledger): array {
        unset($ledger['capabilities'][3]['cells']['rex']['evidence_gap']);

        return $ledger;
    }, 'project_services/rex is unknown without an evidence gap'],
    'a path missing at the pinned commit' => [function (array $ledger): array {
        $ledger['capabilities'][5]['cells']['molly']['sources'][0]['path'] = 'src/AgentBus/RemoteAgentBus.php';

        return $ledger;
    }, 'coordination/molly: src/AgentBus/RemoteAgentBus.php does not exist at sifrious/molly@86290671'],
    'an absence that does not hold' => [function (array $ledger): array {
        $ledger['capabilities'][0]['cells']['molly']['sources'][1]['pattern'] = 'Process::path';

        return $ledger;
    }, 'pty/molly: /Process::path/ matches in src'],
    'a test name the file does not contain' => [function (array $ledger): array {
        $ledger['capabilities'][1]['cells']['molly']['tests'][0]['name'] = 'attaches a viewer to the worker';

        return $ledger;
    }, 'process_supervision/molly cites "attaches a viewer to the worker"'],
    'a dropped capability' => [function (array $ledger): array {
        array_pop($ledger['capabilities']);

        return $ledger;
    }, 'capabilities must be pty, process_supervision'],
    'a Rex license left unexplained' => [function (array $ledger): array {
        unset($ledger['products'][2]['license_gap']);

        return $ledger;
    }, 'rex has an unknown license without a license gap'],
]);
