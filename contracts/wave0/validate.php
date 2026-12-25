<?php

/**
 * Validate every wave 0 fixture against its schema.
 *
 *   php contracts/wave0/validate.php [--autoload=/path/to/vendor/autoload.php] [--fill-hashes]
 *
 * Uses opis/json-schema 2.x, which both Molly and Merry already lock (2.6.3) as a dependency of
 * laravel/mcp. With no --autoload it looks for vendor/autoload.php two folders up (the repository root).
 *
 * Checks, for each schemas/<name>.schema.json:
 *   - the schema compiles and its $id ends in its file name;
 *   - fixtures/<name>/ has minimal.json, full.json and parity.json, and each validates;
 *   - invalid/<name>/ has at least two files, and each is rejected;
 *   - in list snapshots, every item_sha256 and content_sha256 equals the canonical hash (README.md).
 * --fill-hashes rewrites those hashes in the valid list fixtures instead of checking them.
 * Exit 0 when every check holds, 1 otherwise.
 */

use Opis\JsonSchema\Errors\ErrorFormatter;
use Opis\JsonSchema\Validator;

const BASE_ID = 'https://github.com/sifrious/molly/contracts/wave0/schemas/';

$options = getopt('', ['autoload:', 'fill-hashes']);
$root = __DIR__;
$autoload = $options['autoload'] ?? dirname($root, 2).'/vendor/autoload.php';
if (! is_file($autoload)) {
    fwrite(STDERR, "No autoloader at {$autoload}. Run composer install in this repository, or pass --autoload=<a vendor/autoload.php that has opis/json-schema>.\n");
    exit(2);
}
require $autoload;

$fill = array_key_exists('fill-hashes', $options);
$validator = new Validator;
$validator->setMaxErrors(5);
$validator->resolver()->registerPrefix(BASE_ID, $root.'/schemas/');
$formatter = new ErrorFormatter;

/** Canonical JSON: object keys sorted by byte order, arrays in order, no whitespace, slashes and Unicode unescaped. */
function canonical(mixed $value): string
{
    if ($value instanceof stdClass) {
        $properties = get_object_vars($value);
        ksort($properties, SORT_STRING);
        $parts = [];
        foreach ($properties as $key => $item) {
            $parts[] = json_encode((string) $key, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE).':'.canonical($item);
        }

        return '{'.implode(',', $parts).'}';
    }
    if (is_array($value)) {
        return '['.implode(',', array_map(canonical(...), $value)).']';
    }

    return json_encode($value, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION | JSON_THROW_ON_ERROR);
}

/** item_sha256 is the hash of the item without that field; content_sha256 the hash of the items array. */
function hashes(stdClass $snapshot, bool $fill): array
{
    $problems = [];
    if (! isset($snapshot->items) || ! is_array($snapshot->items)) {
        return $problems;
    }
    foreach ($snapshot->items as $index => $item) {
        if (! $item instanceof stdClass || ! property_exists($item, 'item_sha256')) {
            continue;
        }
        $copy = clone $item;
        unset($copy->item_sha256);
        $expected = hash('sha256', canonical($copy));
        if ($fill) {
            $item->item_sha256 = $expected;
        } elseif ($item->item_sha256 !== $expected) {
            $problems[] = "items[{$index}].item_sha256 should be {$expected}";
        }
    }
    $expected = hash('sha256', canonical($snapshot->items));
    if ($fill) {
        $snapshot->content_sha256 = $expected;
    } elseif (($snapshot->content_sha256 ?? null) !== $expected) {
        $problems[] = "content_sha256 should be {$expected}";
    }

    return $problems;
}

$failures = 0;
$checked = 0;
$schemas = glob($root.'/schemas/*.schema.json');
sort($schemas);

foreach ($schemas as $schemaFile) {
    $name = basename($schemaFile, '.schema.json');
    $schema = json_decode((string) file_get_contents($schemaFile));
    if (! $schema instanceof stdClass || ($schema->{'$id'} ?? null) !== BASE_ID.basename($schemaFile)) {
        echo "FAIL  schema {$name}: \$id must be ".BASE_ID.basename($schemaFile)."\n";
        $failures++;

        continue;
    }
    if ($name === 'common') {
        echo "ok    schema common (shared definitions, no fixtures)\n";

        continue;
    }

    foreach (['minimal', 'full', 'parity'] as $required) {
        if (! is_file("{$root}/fixtures/{$name}/{$required}.json")) {
            echo "FAIL  {$name}: fixtures/{$name}/{$required}.json is missing\n";
            $failures++;
        }
    }
    $invalid = glob("{$root}/invalid/{$name}/*.json") ?: [];
    if (count($invalid) < 2) {
        echo "FAIL  {$name}: invalid/{$name}/ needs at least two rejected examples\n";
        $failures++;
    }

    foreach (glob("{$root}/fixtures/{$name}/*.json") ?: [] as $fixture) {
        $checked++;
        $label = "fixtures/{$name}/".basename($fixture);
        $data = json_decode((string) file_get_contents($fixture));
        if ($data === null) {
            echo "FAIL  {$label}: not JSON\n";
            $failures++;

            continue;
        }
        $problems = $data instanceof stdClass && str_starts_with($name, 'list-') ? hashes($data, $fill) : [];
        if ($fill && str_starts_with($name, 'list-')) {
            file_put_contents($fixture, json_encode($data, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION)."\n");
        }
        $result = $validator->validate($data, BASE_ID.$name.'.schema.json');
        if ($result->isValid() && $problems === []) {
            echo "ok    {$label} passes\n";

            continue;
        }
        $failures++;
        echo "FAIL  {$label} should pass\n";
        foreach ($problems as $problem) {
            echo "        {$problem}\n";
        }
        if (! $result->isValid()) {
            foreach ($formatter->formatFlat($result->error()) as $message) {
                echo "        {$message}\n";
            }
            echo '        '.json_encode($formatter->formatKeyed($result->error()), JSON_UNESCAPED_SLASHES)."\n";
        }
    }

    foreach ($invalid as $fixture) {
        $checked++;
        $label = "invalid/{$name}/".basename($fixture);
        $data = json_decode((string) file_get_contents($fixture));
        $result = $validator->validate($data, BASE_ID.$name.'.schema.json');
        if ($result->isValid()) {
            $failures++;
            echo "FAIL  {$label} should be rejected and passed\n";

            continue;
        }
        $first = array_key_first($formatter->formatKeyed($result->error()));
        echo "ok    {$label} rejected at {$first}\n";
    }
}

// Every failure fingerprint in a valid fixture must have the digest of its inputs, as PHP computes it.
$fingerprints = function (mixed $value, string $label) use (&$fingerprints, &$failures, &$checked): void {
    if ($value instanceof stdClass) {
        if (isset($value->digest, $value->inputs) && is_string($value->digest)) {
            $checked++;
            $expected = hash('sha256', json_encode($value->inputs, JSON_UNESCAPED_SLASHES));
            if ($value->digest === $expected) {
                echo "ok    {$label} fingerprint digest matches its inputs\n";
            } else {
                $failures++;
                echo "FAIL  {$label} fingerprint digest should be {$expected}\n";
            }
        }
        foreach (get_object_vars($value) as $item) {
            $fingerprints($item, $label);
        }
    } elseif (is_array($value)) {
        foreach ($value as $item) {
            $fingerprints($item, $label);
        }
    }
};
foreach (glob($root.'/fixtures/*/*.json') ?: [] as $fixture) {
    $fingerprints(json_decode((string) file_get_contents($fixture)), 'fixtures/'.basename(dirname($fixture)).'/'.basename($fixture));
}

// Every route fixture names a hand-off fixture by id, and both hashes are the SHA-256 of the paired files' bytes.
$handoffs = [];
foreach (glob($root.'/fixtures/handoff/*.json') ?: [] as $fixture) {
    $handoffs[json_decode((string) file_get_contents($fixture))->handoff_id] = $fixture;
}
$config = hash_file('sha256', $root.'/fixtures/routing-config/parity.json');
foreach (glob($root.'/fixtures/route/*.json') ?: [] as $fixture) {
    $checked++;
    $label = 'fixtures/route/'.basename($fixture);
    $route = json_decode((string) file_get_contents($fixture));
    $paired = $handoffs[$route->handoff_id] ?? null;
    $problems = [];
    $paired === null && $problems[] = "no fixtures/handoff file has handoff_id {$route->handoff_id}";
    $paired !== null && $route->handoff_sha256 !== hash_file('sha256', $paired) && $problems[] = 'handoff_sha256 should be '.hash_file('sha256', $paired).' ('.basename($paired).')';
    $route->routing_config_sha256 !== $config && $problems[] = "routing_config_sha256 should be {$config} (routing-config/parity.json)";
    if ($problems === []) {
        echo "ok    {$label} pairs with handoff/".basename($paired)." and routing-config/parity.json\n";
    } else {
        $failures++;
        echo "FAIL  {$label}\n        ".implode("\n        ", $problems)."\n";
    }
}

// molly-mcp: every frozen inputSchema (and Merry's subset) must compile, and a sample call must pass.
$samples = [
    'molly_engineering_retrieve' => ['compile' => ['workspace_id' => 'patient-portal', 'account_id' => 'mary', 'base_revision' => str_repeat('a', 40), 'grant' => new stdClass]],
    'molly_engineering_check' => ['compile' => ['workspace_id' => 'patient-portal', 'account_id' => 'mary', 'base_revision' => str_repeat('a', 40), 'grant' => new stdClass], 'candidate' => ['kind' => 'no_answer_found']],
    'molly_engineering_read_source' => ['compile' => ['workspace_id' => 'patient-portal', 'account_id' => 'mary', 'base_revision' => str_repeat('a', 40), 'grant' => new stdClass], 'item_id' => 'item-1'],
    'molly_knowledge' => ['concept' => 'Queue', 'namespace' => 'laravel', 'version' => '12', 'depth' => 2, 'limit' => 20],
    'molly_plan' => ['operation' => 'show', 'id' => 'plan-17'],
    'molly_verify' => ['operation' => 'check_evidence', 'check_id' => 'M04.2', 'attempt' => 1],
];
foreach (['engineering-tools.json', 'php-tools-not-ported.json'] as $file) {
    $document = json_decode((string) file_get_contents("{$root}/molly-mcp/{$file}"));
    foreach ($document->tools as $tool) {
        foreach (['inputSchema', 'enforced_input_schema', 'merry_subset'] as $field) {
            if (! isset($tool->{$field})) {
                continue;
            }
            $checked++;
            $label = "molly-mcp/{$file} {$tool->name} {$field}";
            try {
                $result = $validator->validate(json_decode(json_encode($samples[$tool->name])), $tool->{$field});
            } catch (Throwable $error) {
                $failures++;
                echo "FAIL  {$label} does not compile: {$error->getMessage()}\n";

                continue;
            }
            if ($result->isValid()) {
                echo "ok    {$label} compiles and accepts a sample call\n";
            } else {
                $failures++;
                echo "FAIL  {$label} rejects the sample call\n        ".json_encode($formatter->formatKeyed($result->error()), JSON_UNESCAPED_SLASHES)."\n";
            }
        }
    }
}

const ACCOUNTING_SCHEMA_2_FIELDS = ['request_id', 'request_category', 'prompt_bytes', 'prompt_chars',
    'logical_input_tokens', 'logical_input_tokens_kind', 'tokenizer', 'prompt_tokens_evaluated',
    'prompt_tokens_cached', 'prompt_cache_status', 'load_duration_ns', 'prompt_eval_duration_ns',
    'eval_duration_ns', 'done_reason', 'billed_cost_usd', 'billed_cost_status', 'provider_version',
    'prompt_eval_count_semantics', 'prompt_input_tokens', 'prompt_tokens_uncached'];

// Anchors: Molly's own recorded files must still fit the contracts that extend them.
// Every task.json under crates/molly-run/fixtures must be a valid handoff task, and every recorded
// accounting attempt must be a valid attempt once R7's new fields are added with neutral values.
$molly = dirname($root, 2).'/crates/molly-run/fixtures';
if (! is_dir($molly)) {
    echo "skip  anchors: crates/molly-run/fixtures is not in this checkout (Merry); run this script in the Molly worktree for them\n";
} else {
    $files = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($molly, FilesystemIterator::SKIP_DOTS));
    $tasks = [];
    $accounts = [];
    foreach ($files as $file) {
        if (str_ends_with($file->getFilename(), 'task.json')) {
            $tasks[] = $file->getPathname();
        } elseif ($file->getFilename() === 'accounting.json') {
            $accounts[] = $file->getPathname();
        }
    }
    sort($tasks);
    sort($accounts);
    $neutral = ['schema_version' => 'attempt.v1', 'tier' => 'local', 'provider' => 'ollama', 'route_sha256' => null,
        'usage' => ['input_tokens' => null, 'output_tokens' => null, 'cache_read_tokens' => null, 'cache_write_tokens' => null, 'cost_class' => 'local', 'cost_usd' => null]];
    foreach ($tasks as $path) {
        $checked++;
        $label = 'anchor '.substr($path, strlen(dirname($root, 2)) + 1);
        $result = $validator->validate(json_decode((string) file_get_contents($path)), BASE_ID.'handoff.schema.json#/$defs/molly_task');
        if ($result->isValid()) {
            echo "ok    {$label} is a valid handoff task\n";
        } else {
            $failures++;
            echo "FAIL  {$label} should be a valid handoff task\n        ".json_encode($formatter->formatKeyed($result->error()), JSON_UNESCAPED_SLASHES)."\n";
        }
    }
    foreach ($accounts as $path) {
        $label = 'anchor '.substr($path, strlen(dirname($root, 2)) + 1);
        $document = json_decode((string) file_get_contents($path), true);
        foreach ($document['attempts'] ?? [] as $index => $attempt) {
            $checked++;
            // Accounting schema 2 (MME-9587) adds its own fields to each attempt and writes null
            // for a provider the journal did not record. attempt.v1 describes the record without
            // them (attempts.json holds the attempt.v1 records), so the anchor leaves them out.
            foreach (ACCOUNTING_SCHEMA_2_FIELDS as $field) {
                unset($attempt[$field]);
            }
            if (array_key_exists('provider', $attempt) && $attempt['provider'] === null) {
                unset($attempt['provider']);
            }
            $result = $validator->validate(json_decode(json_encode($attempt + $neutral)), BASE_ID.'attempt.schema.json');
            if ($result->isValid()) {
                echo "ok    {$label} attempts[{$index}] fits attempt.v1\n";
            } else {
                $failures++;
                echo "FAIL  {$label} attempts[{$index}] should fit attempt.v1\n        ".json_encode($formatter->formatKeyed($result->error()), JSON_UNESCAPED_SLASHES)."\n";
            }
        }
    }
}

echo "\n{$checked} fixture(s) checked, {$failures} failure(s).\n";
exit($failures === 0 ? 0 : 1);
