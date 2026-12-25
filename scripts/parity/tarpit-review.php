<?php

declare(strict_types=1);

/*
 * Writes resources/parity/tarpit-review/expected.json, the corpus crates/molly-tarpit is tested
 * against: the exact prompt bytes the PHP Tarpit reviewer sends, the review input it encodes,
 * how it decodes a model's reply, and whether ReviewChanges accepts the decoded review.
 *
 * The reference is PR #159's head (1dffd255), which is not on main. Export it first:
 *
 *   git archive 1dffd255aa5f819f2a7849c5e1acb73affa495a9 src | tar -x -C /tmp/molly-pr159
 *   php scripts/parity/tarpit-review.php --reference=/tmp/molly-pr159 --write
 *   php scripts/parity/tarpit-review.php --reference=/tmp/molly-pr159 --check
 *
 * It needs this checkout's vendor/ (composer install) for laravel/ai and the validator. It
 * calls no model and starts no process.
 */

use Illuminate\Container\Container;
use Illuminate\JsonSchema\JsonSchemaTypeFactory;
use Illuminate\Support\Facades\Facade;
use Illuminate\Translation\ArrayLoader;
use Illuminate\Translation\Translator;
use Illuminate\Validation\Factory as ValidatorFactory;
use Laravel\Ai\Gateway\Concerns\ComposesSchemaInstructions;
use Laravel\Ai\Gateway\Concerns\DecodesStructuredOutput;
use Sifrious\Molly\Actions\ReviewChanges;
use Sifrious\Molly\Agents\TarpitReviewer;
use Sifrious\Molly\Complexity\Structure\ReviewObservations;

const REFERENCE_COMMIT = '1dffd255aa5f819f2a7849c5e1acb73affa495a9';
const JSON_FLAGS = JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR;

$root = dirname(__DIR__, 2);
$dir = $root.'/resources/parity/tarpit-review';
$target = $dir.'/expected.json';

$options = getopt('', ['reference:', 'write', 'check']);
$reference = rtrim((string) ($options['reference'] ?? ''), '/');
if ($reference === '' || ! is_file($reference.'/src/Agents/TarpitReviewer.php')) {
    fwrite(STDERR, 'Pass --reference=<export of '.REFERENCE_COMMIT." with src/>.\n");
    exit(2);
}

require $root.'/vendor/autoload.php';

// The reference's Sifrious\Molly classes win over this checkout's.
spl_autoload_register(function (string $class) use ($reference): void {
    $prefix = 'Sifrious\\Molly\\';
    if (str_starts_with($class, $prefix)) {
        $file = $reference.'/src/'.str_replace('\\', '/', substr($class, strlen($prefix))).'.php';
        if (is_file($file)) {
            require $file;
        }
    }
}, prepend: true);

$container = new Container;
$container->instance('validator', new ValidatorFactory(new Translator(new ArrayLoader, 'en'), $container));
Facade::setFacadeApplication($container);

$referenceFiles = [];
foreach (['src/Agents/TarpitReviewer.php', 'src/Actions/ReviewChanges.php', 'src/Agents/AmpResponse.php', 'src/Complexity/Structure/ReviewObservations.php'] as $file) {
    $referenceFiles[$file] = hash_file('sha256', $reference.'/'.$file);
}
$referenceFiles['vendor/laravel/ai/src/Gateway/Concerns/ComposesSchemaInstructions.php'] = hash_file('sha256', $root.'/vendor/laravel/ai/src/Gateway/Concerns/ComposesSchemaInstructions.php');
$referenceFiles['vendor/laravel/ai/src/Gateway/Concerns/DecodesStructuredOutput.php'] = hash_file('sha256', $root.'/vendor/laravel/ai/src/Gateway/Concerns/DecodesStructuredOutput.php');

$agent = new TarpitReviewer;
$factory = new JsonSchemaTypeFactory;
$gateway = new class
{
    use ComposesSchemaInstructions;
    use DecodesStructuredOutput;

    public function system(string $instructions, array $schema): ?string
    {
        return $this->composeInstructions($instructions, $schema);
    }

    public function decode(string $text): array
    {
        return $this->decodeStructuredOutput($text);
    }
};

// laravel/ai (Ollama and the other HTTP providers): instructions plus the schema as the system message.
$systemChat = $gateway->system($agent->instructions(), $agent->schema($factory));
// AmpResponse: one prompt, the review input after it.
$ampPrefix = $agent->instructions()."\n\nReturn one JSON object matching this schema:\n"
    .json_encode($factory->object($agent->schema($factory))->toArray(), JSON_THROW_ON_ERROR)
    ."\n\nTask data:\n";

$review = (new ReflectionClass(ReviewChanges::class))->newInstanceWithoutConstructor();
$call = fn (string $method, array $arguments) => (new ReflectionMethod(ReviewChanges::class, $method))->invokeArgs($review, $arguments);

/** @param array<string, mixed> $case */
$inputFor = function (array $case): string {
    $structure = $case['structure'] ?? ReviewObservations::unmeasured($case['before'], $case['after'], 'No structure observations were supplied, so check F was reviewed from the files alone.');

    return json_encode(['task' => $case['task'], 'structure' => $structure, 'before' => $case['before'], 'after' => $case['after']], JSON_THROW_ON_ERROR);
};

$inputs = json_decode((string) file_get_contents($dir.'/inputs.json'), true, flags: JSON_THROW_ON_ERROR);
$inputResults = [];
foreach ($inputs as $case) {
    $inputResults[] = [
        'name' => $case['name'],
        'input' => $inputFor($case),
        'problem' => ReviewObservations::problem($case['structure'] ?? ReviewObservations::unmeasured($case['before'], $case['after'], 'x'), $case['before'], $case['after']),
    ];
}

$replies = json_decode((string) file_get_contents($dir.'/replies.json'), true, flags: JSON_THROW_ON_ERROR);
$replyResults = [];
foreach ($replies['cases'] as $case) {
    $context = $replies['contexts'][$case['context']];
    $structure = $context['structure'] ?? ReviewObservations::unmeasured($context['before'], $context['after'], 'No structure observations were supplied, so check F was reviewed from the files alone.');
    $decoded = $gateway->decode($case['text']);
    $valid = $call('hasValidStructure', [$decoded])
        && $call('findingsMatchFiles', [$decoded, $context['after']])
        && @ReviewObservations::citationsMatch($decoded['findings'], $structure);

    try {
        $strict = json_decode($case['text'], true, flags: JSON_THROW_ON_ERROR);
        $strict = is_array($strict) && ! array_is_list($strict) ? $strict : null;
    } catch (JsonException) {
        $strict = null;
    }

    // ReviewChanges::handle() builds the summary after validation. A finding whose observations
    // is "" passes the validator and then throws a TypeError there, so the review fails.
    $summary = null;
    if ($valid) {
        try {
            $summary = @ReviewObservations::summary($structure, $decoded['findings']);
        } catch (TypeError) {
            $valid = false;
        }
    }

    $replyResults[] = [
        'name' => $case['name'],
        'decoded' => json_encode($decoded, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION | JSON_THROW_ON_ERROR),
        'amp_decoded' => $strict === null ? null : json_encode($strict, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION | JSON_THROW_ON_ERROR),
        'valid' => $valid,
        'summary' => $summary,
    ];
}

$json = json_encode([
    'schema_version' => 1,
    'capability' => 'tarpit.review',
    'reference_commit' => REFERENCE_COMMIT,
    'reference_sha256' => $referenceFiles,
    'generator' => 'scripts/parity/tarpit-review.php',
    'system_chat' => $systemChat,
    'amp_prefix' => $ampPrefix,
    'inputs' => $inputResults,
    'replies' => $replyResults,
], JSON_FLAGS)."\n";

if (isset($options['write'])) {
    file_put_contents($target, $json);
    echo 'Wrote '.count($inputResults).' input cases and '.count($replyResults)." reply cases to resources/parity/tarpit-review/expected.json\n";
    exit(0);
}

if (! is_file($target) || file_get_contents($target) !== $json) {
    fwrite(STDERR, "resources/parity/tarpit-review/expected.json is stale. Run with --write.\n");
    exit(1);
}

echo "resources/parity/tarpit-review/expected.json is current.\n";
