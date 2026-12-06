<?php

use Symfony\Component\Process\Process;

/*
 * docs/native-workspace/parity-ledger.json records what Molly, Bloom, Rex and Solo each offer for
 * the capabilities MME-9403 names. parityLedgerProblems() holds the ledger to its rules and reads
 * nothing but the ledger. parityLedgerGitProblems() reads each cited path, absence, test and
 * receipt at its pinned commit. Those tests skip only where the checkout is not a git repository
 * or is a shallow clone without the pinned commit.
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

/**
 * The products and capabilities MME-9403 names, and the repositories these tests can read.
 *
 * @return array{products: list<string>, capabilities: list<string>, pins: list<string>}
 */
function parityLedgerScope(): array
{
    return [
        'products' => ['bloom', 'molly', 'rex', 'solo'],
        'capabilities' => ['attach', 'coordination', 'persistent_sessions', 'process_supervision', 'project_services', 'pty', 'remote_access', 'sandbox', 'scratchpad', 'status_restart_protocol', 'worktree_lock'],
        'pins' => ['sifrious/molly', 'spatie/bloom'],
    ];
}

/**
 * $value with object keys sorted, a list of objects that have an id sorted by id, and any other
 * list sorted by the JSON encoding of its items.
 */
function parityLedgerCanonical(mixed $value): mixed
{
    if (! is_array($value)) {
        return $value;
    }
    $value = array_map(parityLedgerCanonical(...), $value);
    if (! array_is_list($value)) {
        ksort($value, SORT_STRING);

        return $value;
    }
    $key = fn (mixed $item): string => is_array($item) && is_string($item['id'] ?? null) ? $item['id'] : json_encode($item, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE);
    usort($value, fn (mixed $a, mixed $b): int => strcmp($key($a), $key($b)));

    return $value;
}

/**
 * $value must be an object with every field in $required, none of them a blank string, and no
 * field outside $required and $optional.
 *
 * @param  list<string>  $required
 * @param  list<string>  $optional
 * @return list<string>
 */
function parityLedgerFieldProblems(string $where, mixed $value, array $required, array $optional = []): array
{
    if (! is_array($value)) {
        return ["{$where} is not an object"];
    }

    $problems = [];
    foreach ($required as $field) {
        if (! isset($value[$field]) || (is_string($value[$field]) && trim($value[$field]) === '')) {
            $problems[] = "{$where} lacks {$field}";
        }
    }
    foreach (array_diff(array_keys($value), $required, $optional) as $field) {
        $problems[] = "{$where} has {$field}, which does not belong there";
    }

    return $problems;
}

function parityLedgerIsDate(mixed $value): bool
{
    return is_string($value) && preg_match('/^\d{4}-\d{2}-\d{2}$/', $value) === 1;
}

function parityLedgerIsInside(string $path): bool
{
    return $path !== '' && ! str_starts_with($path, '/') && ! in_array('..', explode('/', $path), true);
}

/**
 * Every rule the ledger breaks, one line each. Reads nothing but $ledger.
 *
 * @param  array<string, mixed>  $ledger
 * @return list<string>
 */
function parityLedgerProblems(array $ledger): array
{
    $scope = parityLedgerScope();
    $problems = parityLedgerFieldProblems('the ledger', $ledger, ['capabilities', 'observed_on', 'observing_host', 'pins', 'products']);
    if (! parityLedgerIsDate($ledger['observed_on'] ?? null)) {
        $problems[] = 'observed_on must be a date';
    }

    $pins = array_keys($ledger['pins'] ?? []);
    sort($pins);
    if ($pins !== $scope['pins']) {
        $problems[] = 'pins must be exactly '.implode(' and ', $scope['pins']).', the repositories these tests read';
    }
    foreach ($ledger['pins'] ?? [] as $repository => $pin) {
        array_push($problems, ...parityLedgerFieldProblems("pin {$repository}", $pin, ['commit']));
        if (! preg_match('/^[0-9a-f]{40}$/', (string) ($pin['commit'] ?? ''))) {
            $problems[] = "pin {$repository} needs a 40-character commit";
        }
    }

    $products = array_column($ledger['products'] ?? [], 'id');
    sort($products);
    if ($products !== $scope['products']) {
        $problems[] = 'products must be exactly '.implode(', ', $scope['products']);
    }
    foreach ($ledger['products'] ?? [] as $product) {
        $id = (string) ($product['id'] ?? '?');
        array_push($problems, ...parityLedgerFieldProblems("product {$id}", $product, ['contract_sources', 'id', 'license', 'license_sources', 'public_contract'], ['license_gap']));
        if (($product['license'] ?? null) === 'unknown' && trim((string) ($product['license_gap'] ?? '')) === '') {
            $problems[] = "{$id} has an unknown license without a license gap";
        }
        array_push($problems, ...parityLedgerSourceProblems($ledger, "{$id} license", $product['license_sources'] ?? null));
        array_push($problems, ...parityLedgerSourceProblems($ledger, "{$id} contract", $product['contract_sources'] ?? null));
    }

    $capabilities = array_column($ledger['capabilities'] ?? [], 'id');
    sort($capabilities);
    if ($capabilities !== $scope['capabilities']) {
        $problems[] = 'capabilities must be exactly '.implode(', ', $scope['capabilities']);
    }
    foreach ($ledger['capabilities'] ?? [] as $capability) {
        array_push($problems, ...parityLedgerCapabilityProblems($ledger, $capability));
    }

    $outputs = [];
    foreach ($ledger['capabilities'] ?? [] as $capability) {
        foreach (is_array($capability['receipts'] ?? null) ? $capability['receipts'] : [] as $receipt) {
            $outputs[] = is_array($receipt) ? (string) ($receipt['output'] ?? '') : '';
        }
    }
    foreach (array_keys(array_filter(array_count_values($outputs), fn (int $count): bool => $count > 1)) as $output) {
        $problems[] = "{$output} is the output of more than one receipt";
    }

    return $problems;
}

/**
 * @param  array<string, mixed>  $ledger
 * @param  array<string, mixed>  $capability
 * @return list<string>
 */
function parityLedgerCapabilityProblems(array $ledger, array $capability): array
{
    $id = (string) ($capability['id'] ?? '?');
    $problems = parityLedgerFieldProblems("capability {$id}", $capability, ['cells', 'id', 'question', 'receipts']);

    $cells = is_array($capability['cells'] ?? null) ? $capability['cells'] : [];
    $products = array_keys($cells);
    sort($products);
    if ($products !== parityLedgerScope()['products']) {
        $problems[] = "{$id} needs one cell for each of ".implode(', ', parityLedgerScope()['products']);
    }
    foreach ($cells as $product => $cell) {
        $where = "{$id}/{$product}";
        $status = is_array($cell) ? ($cell['status'] ?? null) : null;
        $fields = match ($status) {
            'exists', 'missing' => ['scope', 'sources', 'status'],
            'unknown' => ['evidence_gap', 'sources', 'status'],
            default => null,
        };
        if ($fields === null) {
            $problems[] = "{$where} has status ".json_encode($status).'; use exists, missing or unknown';

            continue;
        }
        $tests = $product === 'molly' && $status !== 'unknown' ? ['tests'] : [];
        array_push($problems, ...parityLedgerFieldProblems($where, $cell, $fields, $tests));
        array_push($problems, ...parityLedgerSourceProblems($ledger, $where, $cell['sources'] ?? null));
        foreach (is_array($cell['tests'] ?? null) ? $cell['tests'] : [] as $test) {
            array_push($problems, ...parityLedgerFieldProblems("{$where} test", $test, ['file', 'name']));
        }
    }

    $receipts = $capability['receipts'] ?? null;
    if (! is_array($receipts) || ! array_is_list($receipts)) {
        return [...$problems, "{$id}: receipts must be a list"];
    }
    foreach ($receipts as $receipt) {
        array_push($problems, ...parityLedgerReceiptProblems($ledger, $id, $receipt));
    }

    return $problems;
}

/**
 * @param  array<string, mixed>  $ledger
 * @return list<string>
 */
function parityLedgerSourceProblems(array $ledger, string $where, mixed $sources): array
{
    if (! is_array($sources) || $sources === []) {
        return ["{$where} names no source"];
    }

    $problems = [];
    foreach ($sources as $source) {
        $kind = is_array($source) ? ($source['kind'] ?? null) : null;
        $fields = match ($kind) {
            'git' => ['kind', 'path', 'reading', 'repository'],
            'git_absent' => ['kind', 'pathspec', 'pattern', 'reading', 'repository'],
            'doc' => ['kind', 'reading', 'retrieved_on', 'url'],
            'installed' => ['command', 'kind', 'path', 'reading'],
            default => null,
        };
        if ($fields === null) {
            $problems[] = "{$where} cites a source of unknown kind ".json_encode($kind);

            continue;
        }
        $missing = parityLedgerFieldProblems("{$where} {$kind} source", $source, $fields);
        if ($missing !== []) {
            array_push($problems, ...$missing);

            continue;
        }

        $problem = match ($kind) {
            'doc' => str_starts_with($source['url'], 'https://') && parityLedgerIsDate($source['retrieved_on']) && $source['retrieved_on'] <= ($ledger['observed_on'] ?? '')
                ? null : "{$source['url']} needs an https URL and a retrieval date on or before observed_on",
            'installed' => str_starts_with($source['path'], '/') ? null : "installed path {$source['path']} is not absolute",
            default => match (true) {
                ! isset($ledger['pins'][$source['repository']]) => "{$source['repository']} has no pin",
                ! parityLedgerIsInside($source['path'] ?? $source['pathspec']) => ($source['path'] ?? $source['pathspec'])." is not a path inside {$source['repository']}",
                default => null,
            },
        };
        if ($problem !== null) {
            $problems[] = "{$where}: {$problem}";
        }
    }

    return $problems;
}

/**
 * A receipt is the only way a capability claims parity: Molly at a 40-character revision ran
 * command against product on platform and kept its output at
 * docs/native-workspace/receipts/<capability>/<product>-<platform>.txt.
 *
 * @param  array<string, mixed>  $ledger
 * @return list<string>
 */
function parityLedgerReceiptProblems(array $ledger, string $capability, mixed $receipt): array
{
    $where = "{$capability} receipt";
    $problems = parityLedgerFieldProblems($where, $receipt, ['command', 'executed_on', 'exit_code', 'output', 'output_sha256', 'platform', 'product', 'revision']);
    if ($problems !== []) {
        return $problems;
    }

    $output = "docs/native-workspace/receipts/{$capability}/{$receipt['product']}-{$receipt['platform']}.txt";
    $compared = array_values(array_diff(parityLedgerScope()['products'], ['molly']));
    $rules = [
        'exit_code must be 0' => $receipt['exit_code'] === 0,
        'platform must be darwin or linux' => in_array($receipt['platform'], ['darwin', 'linux'], true),
        'executed_on must be a date on or before observed_on' => parityLedgerIsDate($receipt['executed_on']) && $receipt['executed_on'] <= ($ledger['observed_on'] ?? ''),
        'revision must be a 40-character Molly commit' => is_string($receipt['revision']) && preg_match('/^[0-9a-f]{40}$/', $receipt['revision']) === 1,
        'output_sha256 must be 64 lowercase hex characters' => is_string($receipt['output_sha256']) && preg_match('/^[0-9a-f]{64}$/', $receipt['output_sha256']) === 1,
        "output must be {$output}" => $receipt['output'] === $output,
        'product must name the product Molly was compared with: '.implode(', ', $compared) => in_array($receipt['product'], $compared, true),
    ];

    return array_map(fn (string $rule): string => "{$where}: {$rule}", array_keys(array_filter($rules, fn (bool $holds): bool => ! $holds)));
}

function parityLedgerGit(string $checkout, string ...$arguments): Process
{
    $process = new Process(['git', '-C', $checkout, ...$arguments]);
    $process->run();

    return $process;
}

/**
 * Why $checkout cannot check the citations in $repository: it is not a git repository, or it is a
 * shallow clone without the pinned commit. Null otherwise, so a full clone that lacks the pinned
 * commit is checked and fails.
 */
function parityLedgerMissingCommit(array $ledger, string $repository, string $checkout): ?string
{
    $git = fn (string ...$arguments): Process => parityLedgerGit($checkout, ...$arguments);
    $commit = $ledger['pins'][$repository]['commit'];

    if (! $git('rev-parse', '--git-dir')->isSuccessful()) {
        return "git cannot read {$checkout} as a repository, as in a copy without .git, so the {$repository} citations were not checked.";
    }
    if (trim($git('rev-parse', '--is-shallow-repository')->getOutput()) === 'true' && ! $git('cat-file', '-e', "{$commit}^{commit}")->isSuccessful()) {
        return "{$checkout} is a shallow clone without {$repository} commit {$commit}, so the {$repository} citations were not checked.";
    }

    return null;
}

/**
 * Every path, absence, Molly test and receipt in $repository that does not hold at its pinned
 * commit in $checkout. Call parityLedgerMissingCommit() first.
 *
 * @param  array<string, mixed>  $ledger
 * @return list<string>
 */
function parityLedgerGitProblems(array $ledger, string $repository, string $checkout): array
{
    $git = fn (string ...$arguments): Process => parityLedgerGit($checkout, ...$arguments);
    $commit = $ledger['pins'][$repository]['commit'];
    $at = $repository.'@'.substr($commit, 0, 8);
    if (! $git('cat-file', '-e', "{$commit}^{commit}")->isSuccessful()) {
        return ["{$repository} pin {$commit} is not a commit in {$checkout}"];
    }

    $cited = [];
    foreach ($ledger['products'] as $product) {
        foreach ([...$product['license_sources'], ...$product['contract_sources']] as $source) {
            $cited[] = [$product['id'], $source];
        }
    }
    foreach ($ledger['capabilities'] as $capability) {
        foreach ($capability['cells'] as $product => $cell) {
            foreach ($cell['sources'] as $source) {
                $cited[] = ["{$capability['id']}/{$product}", $source];
            }
        }
    }

    $problems = [];
    foreach ($cited as [$where, $source]) {
        if (($source['repository'] ?? null) !== $repository) {
            continue;
        }
        if ($source['kind'] === 'git') {
            if (! $git('cat-file', '-e', "{$commit}:{$source['path']}")->isSuccessful()) {
                $problems[] = "{$where}: {$source['path']} does not exist at {$at}";
            }

            continue;
        }
        if (trim($git('grep', '-I', '-l', '-e', '', $commit, '--', $source['pathspec'])->getOutput()) === '') {
            $problems[] = "{$where}: pathspec {$source['pathspec']} matches no text file at {$at}, so the absence of /{$source['pattern']}/ shows nothing";

            continue;
        }
        $grep = $git('grep', '-I', '-i', '-q', '-E', '-e', $source['pattern'], $commit, '--', $source['pathspec']);
        $problem = match ($grep->getExitCode()) {
            1 => null,
            0 => "/{$source['pattern']}/ matches in {$source['pathspec']} at {$at}, so the cited absence does not hold",
            default => "git grep for /{$source['pattern']}/ failed at {$at}: ".trim($grep->getErrorOutput()),
        };
        if ($problem !== null) {
            $problems[] = "{$where}: {$problem}";
        }
    }

    if ($repository !== 'sifrious/molly') {
        return $problems;
    }

    foreach ($ledger['capabilities'] as $capability) {
        foreach ($capability['cells']['molly']['tests'] ?? [] as $test) {
            $file = $git('show', "{$commit}:{$test['file']}")->getOutput();
            if (! str_contains($file, "it('{$test['name']}'") && ! str_contains($file, "test('{$test['name']}'")) {
                $problems[] = "{$capability['id']}/molly cites \"{$test['name']}\", which is not in {$test['file']} at {$at}";
            }
        }
        foreach ($capability['receipts'] as $receipt) {
            if (! $git('cat-file', '-e', "{$receipt['revision']}^{commit}")->isSuccessful()) {
                $problems[] = "{$capability['id']} receipt: revision {$receipt['revision']} is not a commit in this checkout";

                continue;
            }
            $output = $git('show', "{$receipt['revision']}:{$receipt['output']}");
            if (! $output->isSuccessful() || hash('sha256', $output->getOutput()) !== $receipt['output_sha256']) {
                $problems[] = "{$capability['id']} receipt: {$receipt['output']} is missing at {$receipt['revision']} or its SHA-256 differs from output_sha256";
            }
        }
    }

    return $problems;
}

/**
 * $ledger with one well-formed receipt on the pty capability, after $change.
 *
 * @param  array<string, mixed>  $ledger
 * @param  array<string, mixed>  $change
 * @return array<string, mixed>
 */
function parityLedgerWithReceipt(array $ledger, array $change): array
{
    $receipt = [
        'command' => 'vendor/bin/pest tests/Native/PtyParityTest.php',
        'executed_on' => $ledger['observed_on'],
        'exit_code' => 0,
        'output' => 'docs/native-workspace/receipts/pty/solo-darwin.txt',
        'output_sha256' => str_repeat('a', 64),
        'platform' => 'darwin',
        'product' => 'solo',
        'revision' => $ledger['pins']['sifrious/molly']['commit'],
    ];
    $ledger['capabilities'][parityLedgerAt($ledger['capabilities'], 'pty')]['receipts'] = [array_filter([...$receipt, ...$change], fn (mixed $value): bool => $value !== null)];

    return $ledger;
}

/** @param  list<array<string, mixed>>  $items */
function parityLedgerAt(array $items, string $id): int
{
    return array_search($id, array_column($items, 'id'), true);
}

it('covers each product and capability MME-9403 names and keeps every ledger rule', function (): void {
    expect(parityLedgerProblems(parityLedger()))->toBe([]);
});

it('holds each Molly path, absence, test and receipt at the pinned commit', function (): void {
    $ledger = parityLedger();
    $reason = parityLedgerMissingCommit($ledger, 'sifrious/molly', parityLedgerRoot());
    if ($reason !== null) {
        $this->markTestSkipped($reason);
    }

    expect(parityLedgerGitProblems($ledger, 'sifrious/molly', parityLedgerRoot()))->toBe([]);
});

it('holds each Bloom path and absence at the pinned commit in the BLOOM_ROOT checkout', function (): void {
    $ledger = parityLedger();
    $checkout = getenv('BLOOM_ROOT');
    if (! is_string($checkout) || $checkout === '') {
        $this->markTestSkipped('Set BLOOM_ROOT to a Bloom checkout that contains commit '.$ledger['pins']['spatie/bloom']['commit'].' to check the Bloom citations.');
    }
    $reason = parityLedgerMissingCommit($ledger, 'spatie/bloom', $checkout);
    if ($reason !== null) {
        $this->markTestSkipped($reason);
    }

    expect(parityLedgerGitProblems($ledger, 'spatie/bloom', $checkout))->toBe([]);
});

it('is stored as canonical JSON: keys sorted, lists in their stated order, pretty-printed with a trailing newline', function (): void {
    $canonical = json_encode(parityLedgerCanonical(parityLedger()), JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n";

    expect(file_get_contents(parityLedgerRoot().'/docs/native-workspace/parity-ledger.json'))->toBe($canonical);
});

it('accepts a well-formed receipt, so each receipt rule below is the one that fails', function (): void {
    expect(parityLedgerProblems(parityLedgerWithReceipt(parityLedger(), [])))->toBe([]);
});

it('reports a ledger that breaks a rule, without reading git', function (Closure $break, string $problem): void {
    expect(implode("\n", parityLedgerProblems($break(parityLedger()))))->toContain($problem);
})->with([
    'a receipt that names HEAD as its revision' => [fn (array $ledger): array => parityLedgerWithReceipt($ledger, ['revision' => 'HEAD']), 'pty receipt: revision must be a 40-character Molly commit'],
    'a receipt digest that is not hex' => [fn (array $ledger): array => parityLedgerWithReceipt($ledger, ['output_sha256' => 'not-a-digest']), 'pty receipt: output_sha256 must be 64 lowercase hex characters'],
    'a receipt output outside its capability folder' => [fn (array $ledger): array => parityLedgerWithReceipt($ledger, ['output' => 'composer.json']), 'pty receipt: output must be docs/native-workspace/receipts/pty/solo-darwin.txt'],
    'a receipt whose output names another product' => [fn (array $ledger): array => parityLedgerWithReceipt($ledger, ['product' => 'rex']), 'pty receipt: output must be docs/native-workspace/receipts/pty/rex-darwin.txt'],
    'two receipts that share one output file' => [function (array $ledger): array {
        $ledger = parityLedgerWithReceipt($ledger, []);
        $pty = parityLedgerAt($ledger['capabilities'], 'pty');
        $ledger['capabilities'][$pty]['receipts'][] = [...$ledger['capabilities'][$pty]['receipts'][0], 'command' => 'vendor/bin/pest tests/Native/ResizeParityTest.php'];

        return $ledger;
    }, 'docs/native-workspace/receipts/pty/solo-darwin.txt is the output of more than one receipt'],
    'a receipt that names no product' => [fn (array $ledger): array => parityLedgerWithReceipt($ledger, ['product' => null]), 'pty receipt lacks product'],
    'a receipt that compares Molly with itself' => [fn (array $ledger): array => parityLedgerWithReceipt($ledger, ['product' => 'molly']), 'pty receipt: product must name the product Molly was compared with'],
    'a receipt whose command failed' => [fn (array $ledger): array => parityLedgerWithReceipt($ledger, ['exit_code' => 1]), 'pty receipt: exit_code must be 0'],
    'a cell without sources' => [function (array $ledger): array {
        $ledger['capabilities'][parityLedgerAt($ledger['capabilities'], 'attach')]['cells']['solo']['sources'] = [];

        return $ledger;
    }, 'attach/solo names no source'],
    'an unknown cell without an evidence gap' => [function (array $ledger): array {
        unset($ledger['capabilities'][parityLedgerAt($ledger['capabilities'], 'project_services')]['cells']['rex']['evidence_gap']);

        return $ledger;
    }, 'project_services/rex lacks evidence_gap'],
    'an unknown cell that keeps a scope' => [function (array $ledger): array {
        $ledger['capabilities'][parityLedgerAt($ledger['capabilities'], 'sandbox')]['cells']['solo']['scope'] = 'Confines every process.';

        return $ledger;
    }, 'sandbox/solo has scope, which does not belong there'],
    'a field the README does not define' => [function (array $ledger): array {
        $ledger['schema'] = 'molly.native-parity-ledger/1';

        return $ledger;
    }, 'the ledger has schema, which does not belong there'],
    'a dropped capability' => [function (array $ledger): array {
        array_pop($ledger['capabilities']);

        return $ledger;
    }, 'capabilities must be exactly attach, coordination'],
    'a capability without a Solo cell' => [function (array $ledger): array {
        unset($ledger['capabilities'][parityLedgerAt($ledger['capabilities'], 'pty')]['cells']['solo']);

        return $ledger;
    }, 'pty needs one cell for each of bloom, molly, rex, solo'],
    'a Rex license left unexplained' => [function (array $ledger): array {
        unset($ledger['products'][parityLedgerAt($ledger['products'], 'rex')]['license_gap']);

        return $ledger;
    }, 'rex has an unknown license without a license gap'],
    'a path that leaves the repository' => [function (array $ledger): array {
        $ledger['capabilities'][parityLedgerAt($ledger['capabilities'], 'coordination')]['cells']['molly']['sources'][0]['path'] = '../molly/composer.json';

        return $ledger;
    }, 'coordination/molly: ../molly/composer.json is not a path inside sifrious/molly'],
    'a page read after the ledger was observed' => [function (array $ledger): array {
        $ledger['capabilities'][parityLedgerAt($ledger['capabilities'], 'coordination')]['cells']['solo']['sources'][0]['retrieved_on'] = '2027-01-01';

        return $ledger;
    }, 'coordination/solo: https://soloterm.com/docs/mcp-tools/coordination needs an https URL and a retrieval date on or before observed_on'],
]);

it('fails rather than skips a pin that a full clone does not hold', function (): void {
    $ledger = parityLedger();
    $reason = parityLedgerMissingCommit($ledger, 'sifrious/molly', parityLedgerRoot());
    if ($reason !== null) {
        $this->markTestSkipped($reason);
    }
    $ledger['pins']['sifrious/molly']['commit'] = str_repeat('c', 40);

    expect(parityLedgerMissingCommit($ledger, 'sifrious/molly', parityLedgerRoot()))->toBeNull()
        ->and(parityLedgerGitProblems($ledger, 'sifrious/molly', parityLedgerRoot()))->toBe(['sifrious/molly pin '.str_repeat('c', 40).' is not a commit in '.parityLedgerRoot()]);
});

it('reports a citation that does not hold at the pinned Molly commit', function (Closure $break, string $problem): void {
    $ledger = parityLedger();
    $reason = parityLedgerMissingCommit($ledger, 'sifrious/molly', parityLedgerRoot());
    if ($reason !== null) {
        $this->markTestSkipped($reason);
    }

    expect(implode("\n", parityLedgerGitProblems($break($ledger), 'sifrious/molly', parityLedgerRoot())))->toContain($problem);
})->with([
    'a path missing at the pinned commit' => [function (array $ledger): array {
        $ledger['capabilities'][parityLedgerAt($ledger['capabilities'], 'coordination')]['cells']['molly']['sources'][0]['path'] = 'src/AgentBus/RemoteAgentBus.php';

        return $ledger;
    }, 'coordination/molly: src/AgentBus/RemoteAgentBus.php does not exist at sifrious/molly@86290671'],
    'an absence that does not hold' => [function (array $ledger): array {
        $ledger['capabilities'][parityLedgerAt($ledger['capabilities'], 'pty')]['cells']['molly']['sources'][1]['pattern'] = 'Process::path';

        return $ledger;
    }, 'pty/molly: /Process::path/ matches in src'],
    'an absence whose pathspec matches no file' => [function (array $ledger): array {
        $ledger['capabilities'][parityLedgerAt($ledger['capabilities'], 'pty')]['cells']['molly']['sources'][1]['pathspec'] = 'scr';
        $ledger['capabilities'][parityLedgerAt($ledger['capabilities'], 'pty')]['cells']['molly']['sources'][1]['pattern'] = 'Process::path';

        return $ledger;
    }, 'pty/molly: pathspec scr matches no text file at sifrious/molly@86290671'],
    'an absence whose pathspec holds only binary files' => [function (array $ledger): array {
        $ledger['capabilities'][parityLedgerAt($ledger['capabilities'], 'pty')]['cells']['molly']['sources'][1]['pathspec'] = 'bloom-plugin/Surfaces.bundle/Contents/MacOS/MollySurfaces';
        $ledger['capabilities'][parityLedgerAt($ledger['capabilities'], 'pty')]['cells']['molly']['sources'][1]['pattern'] = 'MollySurface';

        return $ledger;
    }, 'pty/molly: pathspec bloom-plugin/Surfaces.bundle/Contents/MacOS/MollySurfaces matches no text file at sifrious/molly@86290671'],
    'a pin that is not a commit' => [function (array $ledger): array {
        $ledger['pins']['sifrious/molly']['commit'] = str_repeat('c', 40);

        return $ledger;
    }, 'sifrious/molly pin '.str_repeat('c', 40).' is not a commit in'],
    'a test name the file does not contain' => [function (array $ledger): array {
        $ledger['capabilities'][parityLedgerAt($ledger['capabilities'], 'process_supervision')]['cells']['molly']['tests'][0]['name'] = 'attaches a viewer to the worker';

        return $ledger;
    }, 'process_supervision/molly cites "attaches a viewer to the worker"'],
    'a receipt revision that is not a commit here' => [fn (array $ledger): array => parityLedgerWithReceipt($ledger, ['revision' => str_repeat('b', 40)]), 'pty receipt: revision '.str_repeat('b', 40).' is not a commit in this checkout'],
    'a receipt output that is not at its revision' => [fn (array $ledger): array => parityLedgerWithReceipt($ledger, []), 'pty receipt: docs/native-workspace/receipts/pty/solo-darwin.txt is missing at'],
]);
