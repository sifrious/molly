<?php

declare(strict_types=1);

namespace Sifrious\Molly\Complexity\Structure;

use Sifrious\Molly\Complexity\Probes\ProbeResult;
use Sifrious\Molly\Complexity\Probes\ProbeStatus;
use Sifrious\Molly\Workspace\Directory;
use Throwable;

/**
 * Tarpit check F as measurement: file length, function length, executable nesting and
 * duplicate blocks for the files one task may change, before and after the change, against
 * the thresholds TarpitReviewer names. It measures only the bytes it is given; it never
 * reads the filesystem, calls a model, or runs the code it measures. A threshold crossing is
 * a candidate for review, never a blocking finding, and nothing is combined into a score.
 * Unknown is never reported as clean. Definitions and the schema: docs/reference/structure-evidence.md.
 */
final class StructureEvidence
{
    public const int SCHEMA_VERSION = 1;

    public const string KEY = 'tarpit_f';

    public const string ANALYZER_VERSION = '1';

    public const int MAX_FILES = 256;

    public const int MAX_PHP_BYTES = 512 * 1024;

    public const int MAX_TEXT_BYTES = 4 * 1024 * 1024;

    public const array RULES = [
        'tarpit.f.file_length' => ['version' => '1', 'unit' => 'physical_lines', 'threshold' => 400, 'method' => 'line_terminators', 'evidence' => 'exact'],
        'tarpit.f.function_length' => ['version' => '1', 'unit' => 'physical_lines', 'threshold' => 40, 'method' => 'php_token_span', 'evidence' => 'exact'],
        'tarpit.f.nesting_depth' => ['version' => '1', 'unit' => 'levels', 'threshold' => 3, 'method' => 'php_statement_walk', 'evidence' => 'exact'],
        'tarpit.f.duplicate_block' => ['version' => '1', 'unit' => 'code_lines', 'threshold' => 5, 'method' => 'normalized_token_lines', 'evidence' => 'candidate'],
    ];

    public const int JSON = JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_INVALID_UTF8_SUBSTITUTE | JSON_THROW_ON_ERROR;

    private const array CHANGES = ['introduced', 'worsened', 'preexisting', 'improved', 'resolved', 'unknown'];

    private const array CAVEATS = [
        'A threshold crossing is a candidate for review, not a design verdict and not a blocking finding.',
        'Duplicate blocks are exact copies after whitespace and comments are removed. Renamed copies are not found, and a match is not proof of semantic equivalence.',
        'Files PHP cannot parse, files that are not PHP, and files over the size limits are unknown for the rules they could not be measured by, never clean.',
        'PHP sources are read by the PHP version running Molly; syntax newer than that version is reported as malformed.',
    ];

    private const string HAND_VERIFY = <<<'TEXT'
php -r 'foreach (PhpToken::tokenize(file_get_contents($argv[1]), TOKEN_PARSE) as $t) if (! $t->isIgnorable()) echo $t->line, " ", $t->getTokenName(), PHP_EOL;' app/Example.php
TEXT;

    public function __construct(
        private readonly PhpStructure $structure,
        private readonly Observations $observations,
    ) {}

    /**
     * @param  array<string, string|null>  $before  bytes of each in-scope path before the change; null when absent
     * @param  array<string, string|null>  $after  bytes after the change; null when deleted
     */
    public function compare(array $before, array $after): ProbeResult
    {
        $started = hrtime(true);

        try {
            $result = $this->evidence($before, $after);
        } catch (Throwable $exception) {
            $result = $this->result(ProbeStatus::Error, null, null, $exception->getMessage());
        }

        return $result->withDurationMs(intdiv((int) (hrtime(true) - $started), 1_000_000));
    }

    /**
     * Every path in scope, in the order the evidence lists them.
     *
     * @param  array<string, string|null>  $before
     * @param  array<string, string|null>  $after
     * @return list<string>
     */
    public static function paths(array $before, array $after): array
    {
        $paths = array_values(array_unique(array_map('strval', [...array_keys($before), ...array_keys($after)])));
        sort($paths, SORT_STRING);

        return $paths;
    }

    /**
     * SHA-256 of every path in scope with the SHA-256 of its bytes before and after (null when
     * absent). It names the exact snapshots a piece of evidence was measured from.
     *
     * @param  array<string, string|null>  $before
     * @param  array<string, string|null>  $after
     */
    public static function scopeDigest(array $before, array $after): string
    {
        $digest = fn (?string $bytes): ?string => $bytes === null ? null : hash('sha256', $bytes);

        return hash('sha256', json_encode(array_map(fn (string $path): array => [$path, $digest($before[$path] ?? null), $digest($after[$path] ?? null)], self::paths($before, $after)), self::JSON));
    }

    /**
     * Write the evidence as one private JSON file in $directory and return its path. The file
     * holds paths, symbols, line numbers and digests, never source text.
     */
    public function write(ProbeResult $result, string $directory): string
    {
        Directory::ensure($directory, 0700);
        $json = json_encode($result->toArray(), self::JSON | JSON_PRETTY_PRINT)."\n";
        $path = rtrim($directory, '/').'/structure-'.substr(hash('sha256', $json), 0, 16).'.json';
        Directory::replaceFile($path, $json, 'STRUCTURE_EVIDENCE_UNWRITABLE');

        return $path;
    }

    /**
     * @param  array<string, string|null>  $before
     * @param  array<string, string|null>  $after
     */
    private function evidence(array $before, array $after): ProbeResult
    {
        $paths = self::paths($before, $after);
        if ($paths === []) {
            return $this->result(ProbeStatus::Skipped, null, null, 'no_files_in_scope');
        }

        $sides = ['before' => [], 'after' => []];
        foreach ($paths as $position => $path) {
            $sides['before'][$path] = $this->side($path, $before[$path] ?? null, $position);
            $sides['after'][$path] = $this->side($path, $after[$path] ?? null, $position);
        }

        [$observations, $truncated] = $this->observations->all($sides);
        $metrics = [
            'schema_version' => self::SCHEMA_VERSION,
            'analyzer' => ['name' => 'molly-structure', 'version' => self::ANALYZER_VERSION, 'php' => PHP_VERSION],
            'scope_digest' => self::scopeDigest($before, $after),
            'coverage' => $this->coverage($sides),
            'rules' => $this->rules($sides),
            'files' => array_map(fn (string $path): array => ['path' => $path, 'before' => $this->summary($sides['before'][$path]), 'after' => $this->summary($sides['after'][$path])], $paths),
            'observations' => $observations,
        ];

        return $this->result(ProbeStatus::Ok, $metrics, $this->headline($metrics), null, $this->warnings($sides, $truncated));
    }

    /**
     * @return array<string, mixed>
     */
    private function side(string $path, ?string $bytes, int $position): array
    {
        if ($bytes === null) {
            return ['status' => 'absent'];
        }

        $side = ['status' => 'not_run', 'digest' => hash('sha256', $bytes)];

        return match (true) {
            $position >= self::MAX_FILES => [...$side, 'reason' => 'More than '.self::MAX_FILES.' files are in scope.'],
            strlen($bytes) > self::MAX_TEXT_BYTES => [...$side, 'reason' => 'Larger than '.self::MAX_TEXT_BYTES.' bytes.'],
            str_contains($bytes, "\0") => [...$side, 'status' => 'unsupported', 'reason' => 'Binary content.'],
            ! self::isPhp($path) => [...$side, 'status' => 'unsupported', 'reason' => 'Not a PHP source file.', 'physical_lines' => PhpStructure::physicalLines($bytes)],
            strlen($bytes) > self::MAX_PHP_BYTES => [...$side, 'reason' => 'PHP source larger than '.self::MAX_PHP_BYTES.' bytes.', 'physical_lines' => PhpStructure::physicalLines($bytes)],
            default => [...$side, ...$this->structure->measure($bytes)],
        };
    }

    private static function isPhp(string $path): bool
    {
        $path = strtolower($path);

        return str_ends_with($path, '.php') && ! str_ends_with($path, '.blade.php');
    }

    /**
     * @param  array{before: array<string, array<string, mixed>>, after: array<string, array<string, mixed>>}  $sides
     * @return list<array<string, mixed>>
     */
    private function rules(array $sides): array
    {
        $rules = [];
        foreach (self::RULES as $id => $definition) {
            $unknown = Observations::unknownPaths($id, $sides);
            $rules[] = [
                'id' => $id,
                'version' => $definition['version'],
                'unit' => $definition['unit'],
                'threshold' => ['operator' => '>', 'value' => $definition['threshold']],
                'method' => $definition['method'],
                'evidence' => $definition['evidence'],
                'coverage' => match (true) {
                    $unknown === [] => 'complete',
                    count($unknown) === count($sides['after']) => 'none',
                    default => 'partial',
                },
                'unknown_paths' => $unknown,
            ];
        }

        return $rules;
    }

    /**
     * @param  array{before: array<string, array<string, mixed>>, after: array<string, array<string, mixed>>}  $sides
     */
    private function coverage(array $sides): string
    {
        $coverage = array_unique(array_column($this->rules($sides), 'coverage'));

        return count($coverage) === 1 ? $coverage[0] : 'partial';
    }

    /**
     * @param  array<string, mixed>  $side
     * @return array<string, mixed>
     */
    private function summary(array $side): array
    {
        return array_intersect_key($side, array_flip(['status', 'digest', 'physical_lines', 'logical_lines', 'reason', 'gaps']));
    }

    /**
     * @param  array<string, mixed>  $metrics
     */
    private function headline(array $metrics): string
    {
        $observations = $metrics['observations'];
        $files = count($metrics['files']);
        if ($observations === []) {
            return sprintf('No Tarpit F threshold crossed in %s. Coverage: %s.', $metrics['coverage'] === 'complete' ? 'the '.$files.' '.($files === 1 ? 'file' : 'files').' in scope' : 'the files that could be measured', $metrics['coverage']);
        }

        $counts = array_count_values(array_column($observations, 'change'));
        $parts = [];
        foreach (self::CHANGES as $change) {
            if (isset($counts[$change])) {
                $parts[] = $counts[$change].' '.$change;
            }
        }

        return sprintf('%d Tarpit F %s in %d %s in scope: %s. Coverage: %s.', count($observations), count($observations) === 1 ? 'candidate' : 'candidates', $files, $files === 1 ? 'file' : 'files', implode(', ', $parts), $metrics['coverage']);
    }

    /**
     * @param  array{before: array<string, array<string, mixed>>, after: array<string, array<string, mixed>>}  $sides
     * @return list<string>
     */
    private function warnings(array $sides, bool $truncated): array
    {
        $warnings = [];
        foreach ($sides as $when => $files) {
            foreach ($files as $path => $side) {
                array_push($warnings, ...array_map(fn (string $warning): string => $path.' ('.$when.'): '.$warning, $side['warnings'] ?? []));
            }
        }
        if ($truncated) {
            $warnings[] = 'Some repeated runs appear in more than '.DuplicateBlocks::MAX_OCCURRENCES.' places; only the first were compared.';
        }

        return $warnings;
    }

    /**
     * @param  array<string, mixed>|null  $metrics
     * @param  list<string>  $warnings
     */
    private function result(ProbeStatus $status, ?array $metrics, ?string $headline, ?string $skipReason, array $warnings = []): ProbeResult
    {
        return new ProbeResult(
            key: self::KEY,
            name: 'Tarpit F structure',
            prints: 'File length, function length, executable nesting and duplicate blocks for the files a task may change, before and after the change, against the Tarpit F thresholds.',
            status: $status,
            skipReason: $skipReason,
            metrics: $metrics,
            headline: $headline,
            handVerify: self::HAND_VERIFY,
            pairsWith: 'Tarpit check F: Volume',
            caveats: self::CAVEATS,
            notes: ['Logical lines come from PHP tokens, so they can differ from the cloc-compatible line counts of the owned-diff probe, which reads attributes as comments.'],
            warnings: $warnings,
        );
    }
}
