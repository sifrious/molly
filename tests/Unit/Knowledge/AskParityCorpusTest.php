<?php

use Laravel\Mcp\Server\Attributes\Name;
use Sifrious\Molly\Knowledge\Graph;
use Sifrious\Molly\Knowledge\GraphSchema;
use Sifrious\Molly\Mcp\MollyServer;

/*
 * MME-9855. crates/molly-core/tests/ask_parity.rs runs the cited Laravel investigations
 * through the Rust Ask adapters and the PHP graph reader, and records the result in
 * resources/parity/ask/expected.json. These tests check the PHP side of that record:
 * the corpus digests, the store schema PHP reads, and that every Ask capability the
 * matrix marks unsupported for PHP is really absent from src/.
 */

beforeEach(function () {
    $this->dir = dirname(__DIR__, 3).'/resources/parity/ask';
    $this->expected = json_decode((string) file_get_contents($this->dir.'/expected.json'), true, flags: JSON_THROW_ON_ERROR);
    $this->capabilities = json_decode((string) file_get_contents($this->dir.'/capabilities.json'), true, flags: JSON_THROW_ON_ERROR);
});

it('records the digests of the fixture and capability matrix it was built from', function () {
    expect($this->expected['schema'])->toBe('molly.ask_parity_expected.v1')
        ->and($this->expected['fixture_sha256'])->toBe(hash_file('sha256', $this->dir.'/fixture.json'))
        ->and($this->expected['capabilities_sha256'])->toBe(hash_file('sha256', $this->dir.'/capabilities.json'));
});

it('reads the same store schema the Rust adapter wrote', function () {
    $php = ['ddl_sha256' => hash('sha256', (new GraphSchema)->ddl()), 'version' => GraphSchema::VERSION];

    expect($this->expected['schemas']['store']['php'])->toBe($php)
        ->and($this->expected['schemas']['store']['rust'])->toBe($php)
        ->and($this->expected['schemas']['store']['php_parity'])->toBe('match');
});

it('reports every capability as supported or unsupported, with a reason when unsupported', function () {
    expect($this->capabilities['schema'])->toBe('molly.ask_parity_capabilities.v1');

    foreach ($this->capabilities['capabilities'] as $capability) {
        foreach (['rust', 'php'] as $runtime) {
            $status = $capability[$runtime]['status'];

            expect($status)->toBeIn(['supported', 'unsupported']);
            if ($status === 'unsupported') {
                expect($capability[$runtime]['reason'] ?? '')->not->toBe('');
            }
        }
    }
});

it('backs each PHP-supported capability with the PHP read contract', function () {
    $supported = collect($this->capabilities['capabilities'])
        ->filter(fn (array $capability): bool => $capability['php']['status'] === 'supported')
        ->pluck('id')
        ->sort()
        ->values()
        ->all();

    expect($supported)->toBe(['graph.query', 'graph.store_schema'])
        ->and(method_exists(Graph::class, 'query'))->toBeTrue()
        ->and(method_exists(GraphSchema::class, 'ddl'))->toBeTrue();
});

it('has no PHP Ask compiler, citation checker, CLI or MCP tool behind the unsupported entries', function () {
    $contracts = collect($this->capabilities['capabilities'])
        ->filter(fn (array $capability): bool => $capability['php']['status'] === 'unsupported' && str_starts_with($capability['id'], 'ask.'))
        ->pluck('contract')
        ->all();

    expect($contracts)->toBe(['molly.evidence_pack.v2', 'molly.citation_check.v1', 'molly.ask_cli.v1', 'molly.engineering_check.v1']);

    $files = new RecursiveIteratorIterator(new RecursiveDirectoryIterator(dirname(__DIR__, 3).'/src', FilesystemIterator::SKIP_DOTS));
    foreach ($files as $file) {
        $source = (string) file_get_contents($file->getPathname());
        foreach ($contracts as $contract) {
            expect(str_contains($source, $contract))->toBeFalse("{$file->getPathname()} names {$contract}");
        }
    }

    $tools = (new ReflectionClass(MollyServer::class))->getProperty('tools')->getDefaultValue();
    $names = collect($tools)->map(fn (string $tool): string => (new ReflectionClass($tool))->getAttributes(Name::class)[0]->newInstance()->value)->all();

    expect($names)->not->toBeEmpty();
    foreach ($names as $name) {
        expect($name)->not->toStartWith('molly_engineering');
    }
});

it('records PHP Ask as unsupported, never as no answer or a pass', function () {
    foreach ($this->expected['investigations'] as $project => $investigations) {
        foreach ($investigations as $key => $investigation) {
            expect($investigation['outcomes']['php']['ask'])->toBe('unsupported', "{$project}/{$key}")
                ->and($investigation['outcomes']['php']['graph'])->toBe('supported', "{$project}/{$key}");

            foreach ($investigation['parity'] as $row) {
                expect($row['class'])->toBeIn(['match', 'unsupported'], "{$project}/{$key}: {$row['pair']}");
                if (str_contains($row['pair'], 'php.ask')) {
                    expect($row['class'])->toBe('unsupported');
                }
            }
        }
    }

    expect($this->expected['controls']['capability-absent'])->toBe([
        'php.ask' => 'unsupported',
        'rust.call' => ['error' => 'capability_unsupported', 'exit_code' => 3, 'status' => 'unsupported'],
    ]);
});
