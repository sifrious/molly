<?php

// Regenerates tests/fixtures/validation-corpus.jsonl: the rules each handle() passes to
// $request->validate(), run through Laravel's validator on many inputs. Each case holds the JSON
// text of the arguments and the names Validator::failed() reports, as "field:Rule".
// Run from the Molly repository root after `composer install`:
//   php crates/molly-mcp/tests/fixtures/generate_validation_corpus.php > crates/molly-mcp/tests/fixtures/validation-corpus.jsonl
require __DIR__.'/../../../../vendor/autoload.php';

use Illuminate\Translation\ArrayLoader;
use Illuminate\Translation\Translator;
use Illuminate\Validation\Factory;

$factory = new Factory(new Translator(new ArrayLoader, 'en'));

$tools = [
    'knowledge' => [
        'rules' => [
            'concept' => ['required', 'string', 'max:200'],
            'namespace' => ['sometimes', 'string', 'in:laravel,nativephp,tarpit'],
            'version' => ['sometimes', 'string', 'regex:/\\A(?:\\d+|desktop-2|mobile-4|notes-\\d{4}-\\d{2}-\\d{2})\\z/'],
            'depth' => ['sometimes', 'integer', 'between:0,3'],
            'limit' => ['sometimes', 'integer', 'between:1,40'],
            'relations' => ['sometimes', 'array', 'max:20'],
            'relations.*' => ['string', 'regex:/\\A[a-z][a-z0-9_]{0,49}\\z/'],
        ],
        'pools' => [
            'concept' => ['Queue', 'queue', '', ' ', "\t\n", 'x', str_repeat('a', 200), str_repeat('a', 201), str_repeat('é', 200), str_repeat('é', 201), 5, 2.5, true, false, null, [], ['a'], ['k' => 'v'], 1.0E+25],
            'namespace' => ['laravel', 'nativephp', 'tarpit', 'Laravel', 'other', '', ' ', 1, true, null, [], ['laravel']],
            'version' => ['11', '0', '', '11x', "11\n", 'desktop-2', 'mobile-4', 'desktop-3', 'notes-2026-01-02', 'notes-2026-1-02', "notes-2026-01-02\n", 11, 11.0, 11.5, 1.0E+25, true, false, null, [], ['11'], '１１'],
            'depth' => ['.5', '1.', '+2', '-0', '1e3', '1e5000', '1E2', '3.0000000000000000001', '3.0000000000000000000', "2\f", "\v2", "2\n", -0.0, 9223372036854775808, '9223372036854775808', '007', '0x1A', '１', 0, 1, 2, 3, 4, -1, '2', '3', ' 2', '2 ', '2.0', '', 'x', 2.0, 2.5, 3.0000000000000004, 3.1, 1.0E+25, true, false, null, [], [1]],
            'limit' => ['.5', '1.', '+2', '-0', '1e3', '1e5000', '1E2', '3.0000000000000000001', '3.0000000000000000000', "2\f", "\v2", "2\n", -0.0, 9223372036854775808, '9223372036854775808', '007', '0x1A', '１', 0, 1, 20, 40, 41, '20', '41', '0', 20.0, 20.5, -5, 'abc', true, false, null, [], [20]],
            'relations' => [[], ['a'], ['a', 'b'], ['a', 'B'], ['a', 5], ['a', ''], ['a', null], ['Bad'], ['a1_b'], ['1a'], ['a-b'], [str_repeat('a', 50)], [str_repeat('a', 51)], array_fill(0, 20, 'a'), array_fill(0, 21, 'a'), ['k' => 'a'], ['k' => 'A', 'j' => 'b'], 'a', '', 5, true, null, [['a']], ["a\n"], [5], [true]],
        ],
    ],
    'plan' => [
        'rules' => [
            'operation' => ['required', 'in:create,show,answer,suggest'],
            'description' => ['required_if:operation,create', 'string', 'max:1500'],
            'guided' => ['sometimes', 'boolean'],
            'id' => ['required_if:operation,show,answer,suggest', 'string', 'max:100'],
            'step' => ['required_if:operation,answer', 'in:outcome,state,laravel,boundaries,verification'],
            'answer' => ['required_if:operation,answer', 'string', 'max:600'],
        ],
        'pools' => [
            'operation' => ['create', 'show', 'answer', 'suggest', 'delete', 'Show', '', ' ', 1, true, false, null, [], ['show']],
            'description' => ['Plan it', '', ' ', str_repeat('a', 1500), str_repeat('a', 1501), str_repeat('é', 1500), str_repeat('é', 1501), 5, 2.5, true, false, null, [], ['x']],
            'guided' => [true, false, 0, 1, '0', '1', 'true', 'false', '', 2, 1.0, 0.0, null, [], 'yes'],
            'id' => ['abc', '', ' ', str_repeat('a', 100), str_repeat('a', 101), 5, 2.5, true, false, null, [], ['x'], '0'],
            'step' => ['outcome', 'state', 'laravel', 'boundaries', 'verification', 'other', '', ' ', 1, true, null, [], ['outcome']],
            'answer' => ['yes', '', ' ', str_repeat('a', 600), str_repeat('a', 601), 5, true, false, null, [], ['x']],
        ],
    ],
    'verify' => [
        'rules' => [
            'operation' => ['required', 'in:inspect_permissions,run,run_permissionless,retry_native_ui,latest,check_evidence'],
            'evidence' => ['sometimes', 'string', 'max:500'],
            'candidate' => ['sometimes', 'nullable', 'string', 'max:40'],
            'project' => ['sometimes', 'nullable', 'string', 'max:500'],
            'task' => ['sometimes', 'nullable', 'string', 'max:64'],
            'run' => ['sometimes', 'nullable', 'string', 'max:64'],
            'check_id' => ['required_if:operation,check_evidence', 'string', 'max:20'],
            'attempt' => ['sometimes', 'integer', 'min:1'],
        ],
        'pools' => [
            'operation' => ['inspect_permissions', 'run', 'run_permissionless', 'retry_native_ui', 'latest', 'check_evidence', 'bogus', '', 1, true, false, null, [], ['latest']],
            'evidence' => ['/tmp/x', '', ' ', str_repeat('a', 500), str_repeat('a', 501), 5, true, null, [], ['x']],
            'candidate' => [str_repeat('a', 40), str_repeat('a', 41), '', null, 5, true, [], ['x']],
            'project' => ['/p', str_repeat('a', 501), '', null, 5, [], false],
            'task' => ['t', str_repeat('a', 64), str_repeat('a', 65), '', null, 5, [], false],
            'run' => ['r', str_repeat('a', 64), str_repeat('a', 65), '', null, 5, [], false],
            'check_id' => ['M04.2', str_repeat('a', 20), str_repeat('a', 21), '', ' ', 5, 2.5, true, false, null, [], ['x']],
            'attempt' => ['.5', '1.', '+2', '-0', '1e3', '1e5000', '1E2', '3.0000000000000000001', '3.0000000000000000000', "2\f", "\v2", "2\n", -0.0, 9223372036854775808, '9223372036854775808', '007', '0x1A', '１', 1, 2, 0, -1, '1', '0', ' 1', '1.5', 1.0, 1.5, 0.5, 1.0E+25, 1.0E-5, 'x', '', true, false, null, [], [1]],
        ],
    ],
];

mt_srand(20260921);
$cases = [];
foreach ($tools as $tool => $spec) {
    $fields = array_keys($spec['pools']);
    $inputs = [[]];
    // One field at a time over its pool, against a clean base.
    $bases = [
        'knowledge' => ['concept' => 'Queue'],
        'plan' => ['operation' => 'show', 'id' => 'abc'],
        'verify' => ['operation' => 'latest'],
    ];
    $base = $bases[$tool];
    foreach ($fields as $field) {
        foreach ($spec['pools'][$field] as $value) {
            $inputs[] = [...$base, $field => $value];
            $inputs[] = array_filter([...$base, $field => $value], fn ($v, $k) => $k === $field, ARRAY_FILTER_USE_BOTH);
        }
        $without = $base;
        unset($without[$field]);
        $inputs[] = $without;
    }
    // Random combinations, each field absent about a third of the time.
    for ($i = 0; $i < 400; $i++) {
        $input = [];
        foreach ($fields as $field) {
            if (mt_rand(0, 2) === 0) {
                continue;
            }
            $pool = $spec['pools'][$field];
            $input[$field] = $pool[mt_rand(0, count($pool) - 1)];
        }
        $inputs[] = $input;
    }
    // Every operation with each combination of its dependent fields present or absent.
    if ($tool === 'plan' || $tool === 'verify') {
        $operations = array_slice($spec['pools']['operation'], 0, $tool === 'plan' ? 5 : 7);
        $dependents = array_values(array_filter($fields, fn ($f) => $f !== 'operation'));
        foreach ($operations as $operation) {
            for ($mask = 0; $mask < (1 << count($dependents)); $mask++) {
                $input = ['operation' => $operation];
                foreach ($dependents as $bit => $field) {
                    if ($mask & (1 << $bit)) {
                        $input[$field] = $spec['pools'][$field][0];
                    }
                }
                $inputs[] = $input;
            }
        }
    }
    $seen = [];
    foreach ($inputs as $input) {
        $text = json_encode($input === [] ? new stdClass : $input, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION);
        if (isset($seen[$text])) {
            continue;
        }
        $seen[$text] = true;
        // Validate what Rust will parse: the decoded JSON text, as an MCP request delivers it.
        $decoded = json_decode($text, true);
        $failed = [];
        $validator = $factory->make($decoded, $spec['rules']);
        $validator->fails();
        foreach ($validator->failed() as $field => $rules) {
            foreach (array_keys($rules) as $rule) {
                $failed[] = $field.':'.$rule;
            }
        }
        $cases[$tool][] = ['input' => $text, 'failed' => $failed];
    }
}

foreach ($cases as $tool => $list) {
    echo json_encode(['tool' => $tool, 'cases' => $list], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE), "\n";
}
