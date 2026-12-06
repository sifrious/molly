<?php

namespace Sifrious\Molly\Seams;

/**
 * Project every catalogue row into one cell per language, with completeness checks, behavior families, variants and
 * work queues. The catalogue names the behaviors. The coverage file keeps only what a person or a cited source decided:
 * families, platforms, the row digests those decisions were made against, and explicit cell adjudications.
 * A cell without an adjudication is derived from its catalogue row (PHP) or left unknown (Rust, Go, Java).
 * The caller reads both files; this class reads nothing and infers no equivalence.
 */
final class SeamCoverage
{
    public const SCHEMA_VERSION = 1;

    public const CATALOGUE_SCHEMA_VERSION = 1;

    public const VERSION = 'seam-coverage-1';

    public const LANGUAGES = ['php' => 'PHP', 'rust' => 'Rust', 'go' => 'Go', 'java' => 'Java'];

    public const PLATFORMS = ['any', 'android', 'ios', 'linux', 'macos', 'windows'];

    public const DISPOSITIONS = ['native', 'composed', 'partial', 'no_equivalent', 'not_applicable', 'unknown'];

    public const ACTIONS = ['review', 'adjudicate', 'implement', 'verify'];

    public const CHECKS = ['omissions', 'duplicate_ids', 'drift', 'unsupported_values', 'stale_evidence'];

    /** Dispositions that say the behavior exists in a variant. Each one must cite an upstream reference. */
    private const CLAIMS = ['native', 'composed', 'partial'];

    private const MAPPING = ['mapped', 'candidate', 'unmapped'];

    /** The catalogue's availability values. Rust, Go and Java cells are not_implemented until an adapter exists. */
    private const AVAILABILITY = ['executable', 'pending_adapter'];

    private const IMPLEMENTATION = [...self::AVAILABILITY, 'not_implemented'];

    /** Every stored cell names all of these, with null where a value is not known. */
    private const CELL_FIELDS = ['id', 'owner', 'decided_in', 'disposition', 'rationale', 'native_capability', 'upstream_reference', 'evidence_gap', 'variant', 'recorded_against'];

    private const VARIANT_FIELDS = ['framework', 'runtime', 'version', 'platforms'];

    private const CATALOGUE = 'resources/seams/catalogue.json';

    private const COVERAGE = 'resources/seams/coverage.json';

    private const CORE_PACKAGE = 'laravel/framework';

    private const ISSUE = '/\A[A-Z][A-Z0-9]*-[0-9]+\z/';

    /** @var array<string, list<array{id: string, reason: string, expected: mixed, observed: mixed}>> */
    private array $findings;

    private function __construct()
    {
        $this->findings = array_fill_keys(self::CHECKS, []);
    }

    public static function project(array $catalogue, array $coverage): array
    {
        return (new self)->build($catalogue, $coverage);
    }

    private function build(array $catalogue, array $coverage): array
    {
        // A schema change can rename the fields the projection reads, so it stops instead of guessing.
        foreach ([self::CATALOGUE => [$catalogue, self::CATALOGUE_SCHEMA_VERSION], self::COVERAGE => [$coverage, self::SCHEMA_VERSION]] as $file => [$value, $version]) {
            if (($value['schema_version'] ?? null) !== $version) {
                throw new SeamError('COVERAGE_SCHEMA_UNSUPPORTED', 'Molly reads one schema version of this file. Review the schema change and migrate the coverage projection before relying on it.', $file, $version, $value['schema_version'] ?? null);
            }
        }
        $rows = [];
        $digests = [];
        foreach ($catalogue['seams'] as $row) {
            $id = $row['source_guide_id'];
            if (isset($rows[$id])) {
                $this->find('duplicate_ids', $id, 'catalogue_duplicate');

                continue;
            }
            $rows[$id] = $row;
            $digests[$id] = SeamGraphRecords::digest($row);
            if (! in_array($row['availability'], self::AVAILABILITY, true)) {
                $this->find('unsupported_values', $id, 'availability_unsupported', self::AVAILABILITY, $row['availability']);
            }
        }
        uksort($rows, 'strnatcmp');
        $frozen = is_array($coverage['catalogue'] ?? null) ? $coverage['catalogue'] : [];
        $sha256 = SeamGraphRecords::digest($catalogue);
        if ($sha256 !== ($frozen['sha256'] ?? null)) {
            $this->find('drift', 'catalogue', 'catalogue_changed', $frozen['sha256'] ?? null, $sha256);
        }
        $families = $this->index($coverage['families'] ?? [], 'family');
        foreach ($families as $id => $family) {
            if (! is_string($family['name'] ?? null)) {
                $this->find('unsupported_values', $id, 'field_missing', 'name', null);
            }
        }
        $seams = $this->seams($this->index($coverage['seams'] ?? [], 'seam'), $rows, $digests, $families);
        $stored = $this->cells($this->index($coverage['cells'] ?? [], 'cell'), $rows, $digests);

        $cells = [];
        foreach ($rows as $id => $row) {
            foreach (array_keys(self::LANGUAGES) as $language) {
                $cells[] = $this->cell($row, $digests[$id], $language, $seams[$id] ?? null, $stored[$id.'/'.$language] ?? null);
            }
        }
        $this->complete($cells, array_keys($rows));
        $checks = [];
        foreach ($this->findings as $check => $findings) {
            usort($findings, fn (array $left, array $right): int => [$left['id'], $left['reason']] <=> [$right['id'], $right['reason']]);
            $checks[$check] = ['status' => $findings === [] ? 'pass' : 'fail', 'findings' => $findings];
        }
        $output = ['schema_version' => self::SCHEMA_VERSION, 'version' => self::VERSION,
            'status' => array_filter($this->findings) === [] ? 'pass' : 'fail',
            'catalogue' => ['path' => self::CATALOGUE, 'epic' => $catalogue['epic'] ?? null, 'sha256' => $sha256,
                'frozen' => ['commit' => $frozen['commit'] ?? null, 'blob' => $frozen['blob'] ?? null, 'sha256' => $frozen['sha256'] ?? null],
                'adjudicated_in' => $coverage['adjudicated_in'] ?? null],
            'checks' => $checks, 'counts' => $this->counts($rows, $cells),
            'families' => $this->families($families, $seams, $cells), 'variants' => $this->variants($cells),
            'seams' => $this->rows($rows, $digests, $seams), 'cells' => $cells, 'queues' => $this->queues($cells, $rows)];

        return ['digest' => SeamGraphRecords::digest($output), ...$output];
    }

    /**
     * Index a stored list by its id field. Lists keep repeated IDs visible; a JSON object would keep only the last one.
     *
     * @return array<string, array>
     */
    private function index(mixed $entries, string $kind): array
    {
        $index = [];
        foreach (is_array($entries) ? $entries : [] as $position => $entry) {
            $id = is_array($entry) && is_string($entry['id'] ?? null) ? $entry['id'] : null;
            if ($id === null) {
                $this->find('unsupported_values', $kind.'#'.$position, 'field_missing', 'id', null);
            } elseif (isset($index[$id])) {
                $this->find('duplicate_ids', $id, $kind.'_duplicate');
            } else {
                $index[$id] = $entry;
            }
        }

        return $index;
    }

    /** @return array<string, array{families: list<string>, platforms: list<string>}> */
    private function seams(array $entries, array $rows, array $digests, array $families): array
    {
        $seams = [];
        foreach ($entries as $id => $entry) {
            if (! isset($rows[$id])) {
                $this->find('drift', $id, 'removed_or_renamed');

                continue;
            }
            $seams[$id] = ['families' => $this->values($id, $entry['families'] ?? null, array_keys($families), 'family'),
                'platforms' => $this->values($id, $entry['platforms'] ?? null, self::PLATFORMS, 'platform')];
            if (($entry['row_sha256'] ?? null) !== $digests[$id]) {
                $this->find('stale_evidence', $id, 'row_changed', $entry['row_sha256'] ?? null, $digests[$id]);
            }
        }
        foreach (array_keys($rows) as $id) {
            if (! isset($entries[$id])) {
                $this->find('omissions', $id, 'not_adjudicated');
            }
        }
        uksort($seams, 'strnatcmp');

        return $seams;
    }

    /**
     * Keep the supported values of a non-empty family or platform list and report the rest.
     *
     * @return list<string>
     */
    private function values(string $id, mixed $values, array $allowed, string $kind): array
    {
        if (! is_array($values) || ! array_is_list($values) || $values === []) {
            $this->find('omissions', $id, 'no_'.$kind);

            return [];
        }
        $kept = [];
        foreach ($values as $value) {
            if (! in_array($value, $allowed, true)) {
                $this->find('unsupported_values', $id, $kind === 'family' ? 'family_undefined' : 'platform_unsupported', $allowed, $value);
            } elseif (in_array($value, $kept, true)) {
                $this->find('duplicate_ids', $id, $kind.'_repeated', null, $value);
            } else {
                $kept[] = $value;
            }
        }

        return $kept;
    }

    /** Validate stored adjudications. An invalid one is reported and not used, so its cell keeps the derived value. */
    private function cells(array $entries, array $rows, array $digests): array
    {
        $cells = [];
        foreach ($entries as $id => $cell) {
            [$seam, $language] = array_pad(explode('/', $id, 2), 2, null);
            $missing = array_values(array_diff(self::CELL_FIELDS, array_keys($cell)));
            $variant = $cell['variant'] ?? null;
            $problems = array_filter([
                'language_unsupported' => ! isset(self::LANGUAGES[$language]),
                'field_missing' => $missing !== [] || (is_array($variant) && array_diff(self::VARIANT_FIELDS, array_keys($variant)) !== []),
                'disposition_unsupported' => ! in_array($cell['disposition'] ?? null, self::DISPOSITIONS, true),
                'owner_invalid' => ($cell['owner'] ?? null) !== 'unassigned' && ! self::issue($cell['owner'] ?? null),
                'decided_in_invalid' => ! self::issue($cell['decided_in'] ?? null),
                'rationale_missing' => ! is_string($cell['rationale'] ?? null) || trim($cell['rationale']) === '',
                'reference_required' => in_array($cell['disposition'] ?? null, self::CLAIMS, true) && ($cell['upstream_reference'] ?? null) === null,
                'reference_invalid' => ($cell['upstream_reference'] ?? null) !== null && ! (is_string($cell['upstream_reference']) && str_starts_with($cell['upstream_reference'], 'https://')),
                'gap_required' => ($cell['upstream_reference'] ?? null) === null && ! is_string($cell['evidence_gap'] ?? null),
                'variant_invalid' => $variant !== null && ! is_array($variant),
            ]);
            foreach (array_keys($problems) as $reason) {
                $this->find('unsupported_values', $id, $reason, null, $reason === 'field_missing' ? $missing : null);
            }
            if (! isset($rows[$seam])) {
                $this->find('drift', $id, 'removed_or_renamed');

                continue;
            }
            $platforms = is_array($variant) ? $this->values($id, $variant['platforms'] ?? null, self::PLATFORMS, 'platform') : [];
            if ($problems !== [] || (is_array($variant) && count($platforms) !== count($variant['platforms'] ?? []))) {
                continue;
            }
            if ($cell['recorded_against'] !== $digests[$seam]) {
                $this->find('stale_evidence', $id, 'row_changed', $cell['recorded_against'], $digests[$seam]);
            }
            $cells[$id] = $cell;
        }

        return $cells;
    }

    private function cell(array $row, string $digest, string $language, ?array $seam, ?array $stored): array
    {
        $php = $language === 'php';
        $decision = $stored ?? ($php ? $this->php($row, $seam['platforms'] ?? []) : $this->unknown($row, $language));
        $named = $decision['variant'];
        $variant = $named === null ? null : ['id' => self::variantId($language, $named), 'language' => $language, 'framework' => $named['framework'],
            'runtime' => $named['runtime'], 'version' => $named['version'], 'platforms' => $named['platforms']];
        $implementation = $php ? $row['availability'] : 'not_implemented';
        $verification = $php ? $row['verification_state'] : 'NOT_RUN';
        $stale = $stored !== null && $stored['recorded_against'] !== $digest;
        $next = match (true) {
            $stale => 'review',
            $decision['disposition'] === 'unknown' => 'adjudicate',
            ! in_array($decision['disposition'], self::CLAIMS, true) => null,
            $implementation !== 'executable' => 'implement',
            $verification === 'NOT_RUN' => 'verify',
            default => null,
        };
        // A catalogue-derived PHP cell is tracked by the issue the catalogue names for that action. Other cells by their owner.
        $tracked = match (true) {
            $next === null => null,
            $stored === null && $php => match ($next) {
                'implement' => $row['generator'],
                'verify' => $row['verification'],
                default => $row['parent'],
            },
            default => $decision['owner'] === 'unassigned' ? null : $decision['owner'],
        };

        return ['id' => $row['source_guide_id'].'/'.$language, 'source_guide_id' => $row['source_guide_id'], 'language' => $language,
            'families' => $seam['families'] ?? [], 'disposition' => $decision['disposition'],
            'mapping' => match (true) {
                $decision['disposition'] !== 'unknown' => 'mapped',
                $variant !== null => 'candidate',
                default => 'unmapped',
            },
            'implementation' => $implementation, 'verification' => $verification, 'owner' => $decision['owner'],
            'rationale' => $decision['rationale'], 'variant' => $variant, 'native_capability' => $decision['native_capability'],
            'upstream_reference' => $decision['upstream_reference'], 'evidence_gap' => $decision['evidence_gap'],
            'decided_in' => $decision['decided_in'], 'source' => $stored !== null ? 'adjudication' : ($php ? 'catalogue' : 'none'),
            'recorded_against' => $stored['recorded_against'] ?? ($php ? $digest : null), 'stale' => $stale,
            'next_action' => $next, 'tracked_by' => $tracked];
    }

    /** A PHP cell is native when the catalogue pins a PHP upstream test for it. Otherwise the catalogue does not say. */
    private function php(array $row, array $platforms): array
    {
        $package = self::package($row);
        $common = ['owner' => $row['parent'], 'decided_in' => $row['source_guide_id'], 'upstream_reference' => $row['upstream_test']];
        if (! str_ends_with((string) parse_url($row['upstream_test'], PHP_URL_PATH), '.php')) {
            return [...$common, 'disposition' => 'unknown', 'native_capability' => null, 'variant' => null,
                'rationale' => "The pinned upstream test for {$row['name']} is not a PHP file, so the catalogue does not establish a PHP disposition.",
                'evidence_gap' => 'A person must record the PHP disposition with a PHP upstream reference.'];
        }
        $pin = preg_match('~/blob/([0-9a-f]{40})/~', $row['upstream_test'], $match) ? $match[1] : null;

        return [...$common, 'disposition' => 'native', 'native_capability' => $package.': '.$row['name'],
            'rationale' => "Catalogue guide {$row['source_guide_id']} defines {$row['name']} in {$package} and pins its upstream PHP test.",
            'evidence_gap' => $pin === null ? 'The upstream test URL names no commit.' : null,
            'variant' => ['framework' => $package, 'runtime' => 'php', 'version' => $pin, 'platforms' => $platforms]];
    }

    private function unknown(array $row, string $language): array
    {
        $name = self::LANGUAGES[$language];

        return ['owner' => 'unassigned', 'decided_in' => null, 'disposition' => 'unknown', 'native_capability' => null,
            'upstream_reference' => null, 'variant' => null, 'evidence_gap' => "No upstream {$name} reference is recorded.",
            'rationale' => "No {$name} reference has been reviewed for {$row['name']}. Molly does not infer an equivalent from the PHP behavior."];
    }

    /** Count the projected cells against catalogue IDs times languages, without trusting how they were built. */
    private function complete(array $cells, array $ids): void
    {
        $seen = array_count_values(array_column($cells, 'id'));
        foreach ($ids as $id) {
            foreach (array_keys(self::LANGUAGES) as $language) {
                $count = $seen[$id.'/'.$language] ?? 0;
                if ($count !== 1) {
                    $this->find($count === 0 ? 'omissions' : 'duplicate_ids', $id.'/'.$language, $count === 0 ? 'cell_missing' : 'cell_repeated', 1, $count);
                }
            }
        }
        if (count($cells) !== count($ids) * count(self::LANGUAGES)) {
            $this->find('omissions', 'cells', 'cell_count', count($ids) * count(self::LANGUAGES), count($cells));
        }
    }

    private function counts(array $rows, array $cells): array
    {
        $core = count(array_filter($rows, fn (array $row): bool => self::package($row) === self::CORE_PACKAGE));
        $tally = fn (array $cells): array => [
            'disposition' => self::tally($cells, 'disposition', self::DISPOSITIONS), 'mapping' => self::tally($cells, 'mapping', self::MAPPING),
            'implementation' => self::tally($cells, 'implementation', self::IMPLEMENTATION),
            'verification' => self::tally($cells, 'verification', array_values(array_unique(['NOT_RUN', ...array_column($cells, 'verification')])))];
        $languages = [];
        foreach (array_keys(self::LANGUAGES) as $language) {
            $languages[$language] = $tally(array_filter($cells, fn (array $cell): bool => $cell['language'] === $language));
        }

        return ['rows' => count($rows), 'core' => $core, 'ecosystem' => count($rows) - $core, 'languages' => count(self::LANGUAGES),
            'cells' => count($cells), ...$tally($cells), 'by_language' => $languages];
    }

    private static function tally(array $cells, string $field, array $keys): array
    {
        $counts = array_fill_keys($keys, 0);
        foreach ($cells as $cell) {
            $counts[$cell[$field]] = ($counts[$cell[$field]] ?? 0) + 1;
        }

        return $counts;
    }

    /** Families map many-to-many to seams and, through their cells, to variants. */
    private function families(array $families, array $seams, array $cells): array
    {
        $rows = [];
        foreach ($families as $id => $family) {
            $variants = [];
            foreach ($cells as $cell) {
                if ($cell['variant'] !== null && in_array($id, $cell['families'], true)) {
                    $variants[$cell['variant']['id']] = true;
                }
            }
            ksort($variants, SORT_STRING);
            $rows[] = ['id' => $id, 'name' => $family['name'] ?? null,
                'seams' => array_keys(array_filter($seams, fn (array $seam): bool => in_array($id, $seam['families'], true))),
                'primary' => count(array_filter($seams, fn (array $seam): bool => ($seam['families'][0] ?? null) === $id)), 'variants' => array_keys($variants)];
        }
        usort($rows, fn (array $left, array $right): int => strcmp($left['id'], $right['id']));

        return $rows;
    }

    private function variants(array $cells): array
    {
        $variants = [];
        foreach ($cells as $cell) {
            if ($cell['variant'] === null) {
                continue;
            }
            $id = $cell['variant']['id'];
            $variants[$id] ??= [...$cell['variant'], 'families' => [], 'cells' => []];
            $variants[$id]['families'] = array_values(array_unique([...$variants[$id]['families'], ...$cell['families']]));
            $variants[$id]['cells'][] = $cell['id'];
        }
        ksort($variants, SORT_STRING);

        return array_values(array_map(function (array $variant): array {
            sort($variant['families'], SORT_STRING);

            return $variant;
        }, $variants));
    }

    private function rows(array $rows, array $digests, array $seams): array
    {
        return array_values(array_map(fn (array $row): array => ['id' => $row['source_guide_id'], 'name' => $row['name'],
            'package' => self::package($row), 'layer' => current(array_filter($row['labels'], fn (string $label): bool => ! str_starts_with($label, 'package:'))) ?: null,
            'core' => self::package($row) === self::CORE_PACKAGE, 'guide_url' => $row['guide_url'], 'upstream_test' => $row['upstream_test'],
            'tickets' => ['parent' => $row['parent'], 'generator' => $row['generator'], 'verification' => $row['verification']],
            'families' => $seams[$row['source_guide_id']]['families'] ?? [], 'platforms' => $seams[$row['source_guide_id']]['platforms'] ?? [],
            'row_sha256' => $digests[$row['source_guide_id']]], $rows));
    }

    /**
     * One queue per primary family and language. Each cell appears once, under its first family, and names the issue that
     * already tracks it. Untracked items are the work no existing issue covers.
     */
    private function queues(array $cells, array $rows): array
    {
        $queues = [];
        foreach ($cells as $cell) {
            if ($cell['next_action'] === null) {
                continue;
            }
            $family = $cell['families'][0] ?? null;
            $key = ($family ?? 'unclassified').'/'.$cell['language'];
            $queues[$key] ??= ['id' => $key, 'family' => $family, 'language' => $cell['language'],
                'actions' => array_fill_keys(self::ACTIONS, 0), 'tracked' => 0, 'untracked' => 0, 'items' => []];
            $queues[$key]['actions'][$cell['next_action']]++;
            $queues[$key][$cell['tracked_by'] === null ? 'untracked' : 'tracked']++;
            $row = $rows[$cell['source_guide_id']];
            $queues[$key]['items'][] = ['cell' => $cell['id'], 'name' => $row['name'], 'guide_url' => $row['guide_url'],
                'next_action' => $cell['next_action'], 'tracked_by' => $cell['tracked_by'], 'also_in' => array_slice($cell['families'], 1)];
        }
        ksort($queues, SORT_STRING);

        return array_values($queues);
    }

    private function find(string $check, string $id, string $reason, mixed $expected = null, mixed $observed = null): void
    {
        $this->findings[$check][] = ['id' => $id, 'reason' => $reason, 'expected' => $expected, 'observed' => $observed];
    }

    private static function issue(mixed $value): bool
    {
        return is_string($value) && preg_match(self::ISSUE, $value) === 1;
    }

    private static function package(array $row): ?string
    {
        $label = current(array_filter($row['labels'], fn (string $label): bool => str_starts_with($label, 'package:')));

        return $label === false ? null : substr($label, strlen('package:'));
    }

    private static function variantId(string $language, array $variant): string
    {
        return implode(':', [$language, $variant['framework'] ?? 'unspecified', $variant['runtime'] ?? 'unspecified',
            $variant['version'] ?? 'unpinned', implode('+', $variant['platforms'] ?? []) ?: 'unspecified']);
    }
}
