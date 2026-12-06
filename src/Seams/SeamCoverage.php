<?php

namespace Sifrious\Molly\Seams;

/**
 * Project every catalogue row into one cell per language, with coverage checks, behavior families and work queues.
 * The catalogue names the behaviors. The coverage file keeps only what a person or a cited source decided: families,
 * platforms per package, the owner of cells nobody has adjudicated, the row digests those decisions were made against,
 * and explicit cell adjudications. A cell without an adjudication is derived from its catalogue row and bundled pack
 * (PHP) or left unknown (Rust, Go, Java). A bundled pack's conformance file adds the recorded result of each language
 * variant to the cells of its row. The caller reads the files and computes the catalogue's Git blob hash;
 * this class reads nothing, runs nothing and infers no equivalence.
 */
final class SeamCoverage
{
    public const SCHEMA_VERSION = 1;

    public const CATALOGUE_SCHEMA_VERSION = 1;

    public const VERSION = 'seam-coverage-2';

    public const LANGUAGES = ['php' => 'PHP', 'rust' => 'Rust', 'go' => 'Go', 'java' => 'Java'];

    public const PLATFORMS = ['any', 'android', 'ios', 'linux', 'macos', 'windows'];

    public const DISPOSITIONS = ['native', 'composed', 'partial', 'no_equivalent', 'not_applicable', 'unknown'];

    public const ACTIONS = ['review', 'adjudicate', 'implement', 'verify'];

    public const CHECKS = ['omissions', 'duplicate_ids', 'drift', 'unsupported_values', 'stale_evidence'];

    /** The result of one variant record in a pack's conformance file. */
    public const EVIDENCE_STATUSES = ['PASS', 'FAIL', 'BLOCKED', 'NOT_RUN'];

    /** The catalogue fields family and cell decisions depend on. row_sha256 hashes only these, so recording a result does not stale a decision. */
    public const ROW_FIELDS = ['source_guide_id', 'name', 'labels', 'upstream_test', 'fixtures_and_cases'];

    /** Dispositions that say the behavior exists in a variant. Each needs an upstream reference and a named variant. */
    private const CLAIMS = ['native', 'composed', 'partial'];

    private const MAPPING = ['mapped', 'candidate', 'unmapped'];

    private const AVAILABILITY = ['executable', 'pending_adapter'];

    private const IMPLEMENTATION = [...self::AVAILABILITY, 'not_implemented'];

    private const VERIFICATION = ['NOT_RUN', 'covered_by_local_fixture_tests'];

    private const ROW_REQUIRED = ['source_guide_id', 'name', 'parent', 'generator', 'verification', 'labels', 'availability', 'guide_url', 'upstream_test', 'fixtures_and_cases', 'verification_state'];

    /** Every stored cell names all of these, with null where a value is not known. */
    private const CELL_FIELDS = ['id', 'owner', 'decided_in', 'disposition', 'rationale', 'native_capability', 'upstream_reference', 'evidence_gap', 'variant', 'recorded_against'];

    private const VARIANT_FIELDS = ['framework', 'runtime', 'version', 'platforms'];

    /** Every conformance variant record names all of these, with null where a value does not apply. */
    private const RECORD_FIELDS = ['id', 'language', 'framework', 'status', 'revision', 'command', 'exit_code', 'artifact_sha256', 'invariants', 'steps', 'blocker', 'limitation'];

    /** An executed record names the pack, contract, invariants, packages and PHP minor version it ran, so a later edit to the pack, contract or invariants marks it stale. */
    private const REVISION_FIELDS = ['pack', 'pack_version', 'pack_sha256', 'contract_sha256', 'invariants_sha256', 'packages', 'php'];

    /** The only conformance file schema this version reads. */
    private const CONFORMANCE_SCHEMA_VERSION = 1;

    private const CATALOGUE = 'resources/seams/catalogue.json';

    private const COVERAGE = 'resources/seams/coverage.json';

    private const CORE_PACKAGE = 'laravel/framework';

    private const ISSUE = '/\A[A-Z][A-Z0-9]*-[0-9]+\z/';

    /** @var array<string, list<array{id: string, reason: string, expected: mixed, observed: mixed}>> */
    private array $findings;

    /** @var array<string, true> Catalogue IDs present but refused, so decisions naming them are not reported as drift. */
    private array $refused = [];

    private function __construct()
    {
        $this->findings = array_fill_keys(self::CHECKS, []);
    }

    /**
     * @param  string  $blob  The Git blob hash of the catalogue file's bytes, as the caller read them.
     * @param  list<array{id: string, source_guide_id: string, package: string, versions: string, digest?: string, conformance?: ?array}>  $packs  Bundled pack manifests, with each pack's digest and conformance file.
     */
    public static function project(array $catalogue, array $coverage, string $blob, array $packs): array
    {
        return (new self)->build($catalogue, $coverage, $blob, $packs);
    }

    /** The digest a seam or cell decision is recorded against: the decision's catalogue fields, keys sorted. */
    public static function rowDigest(array $row): string
    {
        return SeamGraphRecords::digest(self::sorted(array_intersect_key($row, array_flip(self::ROW_FIELDS))));
    }

    /**
     * The default view keeps status, checks, counts, families and queues. A seam or family filter adds the matching
     * catalogue rows and their cells. The digest always covers the whole projection, so every view of one projection shares it.
     */
    public static function view(array $projection, ?string $seam = null, ?string $family = null): array
    {
        $view = array_diff_key($projection, array_flip(['seams', 'cells']));
        if ($seam === null && $family === null) {
            return $view;
        }
        if ($seam !== null && ! in_array($seam, array_column($projection['seams'], 'id'), true)) {
            throw new SeamError('INPUT_INVALID', 'No catalogue row has this ID. Run molly:seam coverage --json and use a source_guide_id from it.', 'seam', null, $seam);
        }
        if ($family !== null && ! in_array($family, array_column($projection['families'], 'id'), true)) {
            throw new SeamError('INPUT_INVALID', 'No behavior family has this ID.', 'family', array_column($projection['families'], 'id'), $family);
        }
        $seams = array_values(array_filter($projection['seams'], fn (array $row): bool => ($seam === null || $row['id'] === $seam)
            && ($family === null || in_array($family, $row['families'], true))));
        $ids = array_column($seams, 'id');

        return [...$view, 'filter' => ['seam' => $seam, 'family' => $family], 'seams' => $seams,
            'cells' => array_values(array_filter($projection['cells'], fn (array $cell): bool => in_array($cell['source_guide_id'], $ids, true)))];
    }

    private function build(array $catalogue, array $coverage, string $blob, array $packs): array
    {
        // A schema change can rename the fields the projection reads, so it stops instead of guessing.
        foreach ([self::CATALOGUE => [$catalogue, self::CATALOGUE_SCHEMA_VERSION], self::COVERAGE => [$coverage, self::SCHEMA_VERSION]] as $file => [$value, $version]) {
            if (($value['schema_version'] ?? null) !== $version) {
                throw new SeamError('COVERAGE_SCHEMA_UNSUPPORTED', 'Molly reads one schema version of this file. Review the schema change and migrate the coverage projection before relying on it.', $file, $version, $value['schema_version'] ?? null);
            }
        }
        [$rows, $digests] = $this->rows($catalogue['seams'] ?? []);
        $frozen = is_array($coverage['catalogue'] ?? null) ? $coverage['catalogue'] : [];
        $sha256 = SeamGraphRecords::digest($catalogue);
        foreach (['sha256' => $sha256, 'blob' => $blob] as $key => $observed) {
            if ($observed !== ($frozen[$key] ?? null)) {
                $this->find('drift', 'catalogue', 'catalogue_'.$key.'_changed', $frozen[$key] ?? null, $observed);
            }
        }
        $families = $this->index($coverage['families'] ?? [], 'family');
        foreach ($families as $id => $family) {
            if (! is_string($family['name'] ?? null)) {
                $this->find('unsupported_values', $id, 'field_missing', null, ['name']);
            }
        }
        $platforms = $this->platforms($this->index($coverage['platforms'] ?? [], 'package'), $rows);
        $seams = $this->seams($this->index($coverage['seams'] ?? [], 'seam'), $rows, $digests, $families);
        $owner = $coverage['default_owner'] ?? null;
        if (! self::issue($owner)) {
            $this->find('unsupported_values', 'default_owner', 'owner_invalid', 'an issue ID', $owner);
            $owner = null;
        }
        $packs = $this->packs($packs, $rows);
        $stored = $this->cells($this->index($coverage['cells'] ?? [], 'cell'), $rows, $digests);
        $evidence = $this->evidence($packs, $rows);

        $cells = [];
        foreach ($rows as $id => $row) {
            $context = ['families' => $seams[$id] ?? [], 'platforms' => $platforms[self::package($row)] ?? [], 'pack' => $packs[$id][0] ?? null, 'owner' => $owner];
            foreach (array_keys(self::LANGUAGES) as $language) {
                $cells[] = $this->cell($row, $digests[$id], $language, $context, $stored[$id.'/'.$language] ?? null, $evidence[$id.'/'.$language] ?? []);
            }
        }
        $checks = [];
        foreach ($this->findings as $check => $findings) {
            usort($findings, fn (array $left, array $right): int => [$left['id'], $left['reason']] <=> [$right['id'], $right['reason']]);
            $checks[$check] = ['status' => $findings === [] ? 'pass' : 'fail', 'findings' => $findings];
        }
        $output = ['schema_version' => self::SCHEMA_VERSION, 'version' => self::VERSION,
            'status' => array_filter($this->findings) === [] ? 'pass' : 'fail',
            'catalogue' => ['path' => self::CATALOGUE, 'epic' => $catalogue['epic'] ?? null, 'sha256' => $sha256, 'blob' => $blob,
                // Nothing offline can prove the commit, so it stays labelled as unchecked provenance.
                'frozen' => ['sha256' => $frozen['sha256'] ?? null, 'blob' => $frozen['blob'] ?? null, 'commit' => $frozen['commit'] ?? null, 'commit_checked' => false]],
            'checks' => $checks, 'counts' => $this->counts($rows, $cells), 'families' => $this->families($families, $seams, $cells),
            'queues' => $this->queues($cells), 'seams' => $this->provenance($rows, $digests, $seams, $platforms, $packs), 'cells' => $cells];

        return ['digest' => SeamGraphRecords::digest($output), ...$output];
    }

    /**
     * Keep each catalogue row the projection can read. A row missing a field it needs is reported and not projected.
     *
     * @return array{0: array<string, array>, 1: array<string, string>}
     */
    private function rows(mixed $entries): array
    {
        $rows = [];
        $digests = [];
        foreach (is_array($entries) ? $entries : [] as $position => $row) {
            $id = is_array($row) && is_string($row['source_guide_id'] ?? null) ? $row['source_guide_id'] : 'catalogue#'.$position;
            $missing = is_array($row) ? array_values(array_filter(self::ROW_REQUIRED, fn (string $field): bool => $field === 'labels'
                ? ! is_array($row['labels'] ?? null) || ! array_is_list($row['labels']) || array_filter($row['labels'], 'is_string') !== $row['labels'] || self::package($row) === null
                : ! is_string($row[$field] ?? null))) : self::ROW_REQUIRED;
            if ($missing !== []) {
                $this->find('unsupported_values', $id, 'field_missing', null, $missing);
                $this->refused[$id] = true;

                continue;
            }
            if (isset($rows[$id])) {
                $this->find('duplicate_ids', $id, 'catalogue_duplicate');

                continue;
            }
            foreach (['availability' => self::AVAILABILITY, 'verification_state' => self::VERIFICATION] as $field => $allowed) {
                if (! in_array($row[$field], $allowed, true)) {
                    $this->find('unsupported_values', $id, $field.'_unsupported', $allowed, $row[$field]);
                }
            }
            $rows[$id] = $row;
            $digests[$id] = self::rowDigest($row);
        }
        uksort($rows, 'strnatcmp');

        return [$rows, $digests];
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
                $this->find('unsupported_values', $kind.'#'.$position, 'field_missing', null, ['id']);
            } elseif (isset($index[$id])) {
                $this->find('duplicate_ids', $id, $kind.'_duplicate');
            } else {
                $index[$id] = $entry;
            }
        }

        return $index;
    }

    /** @return array<string, list<string>> Target platforms by catalogue package. */
    private function platforms(array $entries, array $rows): array
    {
        $packages = array_values(array_unique(array_map(self::package(...), $rows)));
        $platforms = [];
        foreach ($entries as $package => $entry) {
            if (! in_array($package, $packages, true)) {
                $this->find('drift', $package, 'removed_or_renamed');

                continue;
            }
            $platforms[$package] = $this->values($package, $entry['platforms'] ?? null, self::PLATFORMS, 'platform') ?? [];
        }
        foreach ($packages as $package) {
            if (! isset($entries[$package])) {
                $this->find('omissions', $package, 'no_platform');
            }
        }

        return $platforms;
    }

    /** @return array<string, list<string>> Families by catalogue ID, primary first. */
    private function seams(array $entries, array $rows, array $digests, array $families): array
    {
        $seams = [];
        foreach ($entries as $id => $entry) {
            if (! isset($rows[$id])) {
                $this->gone($id, $id);

                continue;
            }
            $seams[$id] = $this->values($id, $entry['families'] ?? null, array_keys($families), 'family') ?? [];
            if (($entry['row_sha256'] ?? null) !== $digests[$id]) {
                $this->find('stale_evidence', $id, 'row_changed', $entry['row_sha256'] ?? null, $digests[$id]);
            }
        }
        foreach (array_keys($rows) as $id) {
            if (! isset($entries[$id])) {
                $this->find('omissions', $id, 'not_adjudicated');
            }
        }
        $used = array_merge([], ...array_values($seams));
        foreach (array_keys($families) as $family) {
            if (! in_array($family, $used, true)) {
                $this->find('drift', $family, 'family_unused');
            }
        }
        uksort($seams, 'strnatcmp');

        return $seams;
    }

    /**
     * Read a non-empty family or platform list. Any refused value refuses the whole list, so nothing half-valid is used.
     *
     * @return list<string>|null
     */
    private function values(string $id, mixed $values, array $allowed, string $kind): ?array
    {
        if (! is_array($values) || ! array_is_list($values) || $values === []) {
            $this->find('omissions', $id, 'no_'.$kind, null, $values);

            return null;
        }
        $refused = false;
        foreach ($values as $position => $value) {
            if (! in_array($value, $allowed, true)) {
                $this->find('unsupported_values', $id, $kind === 'family' ? 'family_undefined' : 'platform_unsupported', $allowed, $value);
                $refused = true;
            } elseif (in_array($value, array_slice($values, 0, $position), true)) {
                $this->find('duplicate_ids', $id, $kind.'_repeated', null, $value);
                $refused = true;
            }
        }
        if ($kind === 'platform' && in_array('any', $values, true) && count($values) > 1) {
            $this->find('unsupported_values', $id, 'platform_contradictory', ['any'], $values);
            $refused = true;
        }

        return $refused ? null : $values;
    }

    /**
     * Bundled packs by the catalogue row they implement, sorted by pack ID. A pack that names no catalogue row, or a row
     * of another package, is drift and is not used.
     *
     * @return array<string, list<array{id: string, versions: string, digest: ?string, conformance: ?array}>>
     */
    private function packs(array $packs, array $rows): array
    {
        usort($packs, fn (array $left, array $right): int => strcmp($left['id'], $right['id']));
        $byRow = [];
        foreach ($packs as $pack) {
            if (! isset($rows[$pack['source_guide_id']])) {
                $this->gone($pack['id'], $pack['source_guide_id']);

                continue;
            }
            $package = self::package($rows[$pack['source_guide_id']]);
            if ($pack['package'] !== $package) {
                $this->find('drift', $pack['id'], 'pack_package_mismatch', $package, $pack['package']);

                continue;
            }
            $byRow[$pack['source_guide_id']][] = ['id' => $pack['id'], 'versions' => $pack['versions'], 'pack_version' => $pack['pack_version'] ?? null,
                'steps' => $pack['steps'] ?? [], 'digest' => $pack['digest'] ?? null, 'conformance' => $pack['conformance'] ?? null,
                'conformance_error' => $pack['conformance_error'] ?? null];
        }

        return $byRow;
    }

    /** Validate stored adjudications. A refused one is reported and never used, so its cell keeps the derived value. */
    private function cells(array $entries, array $rows, array $digests): array
    {
        $cells = [];
        foreach ($entries as $id => $cell) {
            [$seam, $language] = array_pad(explode('/', $id, 2), 2, null);
            $variant = $cell['variant'] ?? null;
            $missing = array_values(array_diff(self::CELL_FIELDS, array_keys($cell)));
            if (is_array($variant)) {
                $missing = [...$missing, ...array_map(fn (string $field): string => 'variant.'.$field, array_values(array_diff(self::VARIANT_FIELDS, array_keys($variant))))];
            }
            $reference = $cell['upstream_reference'] ?? null;
            $claim = in_array($cell['disposition'] ?? null, self::CLAIMS, true);
            $gap = is_string($cell['evidence_gap'] ?? null) && trim($cell['evidence_gap']) !== '';
            $problems = array_keys(array_filter([
                'language_unsupported' => ! isset(self::LANGUAGES[$language]),
                'field_missing' => $missing !== [],
                'disposition_unsupported' => ! in_array($cell['disposition'] ?? null, self::DISPOSITIONS, true),
                'owner_invalid' => ! self::issue($cell['owner'] ?? null),
                'decided_in_invalid' => ! self::issue($cell['decided_in'] ?? null),
                'rationale_missing' => ! is_string($cell['rationale'] ?? null) || trim($cell['rationale']) === '',
                'reference_required' => $claim && $reference === null,
                'reference_invalid' => $reference !== null && ! (is_string($reference) && str_starts_with($reference, 'https://')),
                'variant_required' => $claim && $variant === null,
                'variant_invalid' => $variant !== null && ! is_array($variant),
                // Every cell has a version and a native capability, or says what is missing.
                'gap_required' => ! $gap && ($reference === null || ($cell['native_capability'] ?? null) === null || ($variant['version'] ?? null) === null),
            ]));
            foreach ($problems as $reason) {
                $this->find('unsupported_values', $id, $reason, null, $reason === 'field_missing' ? $missing : null);
            }
            $platforms = is_array($variant) ? $this->values($id, $variant['platforms'] ?? null, self::PLATFORMS, 'platform') : [];
            if (! isset($rows[$seam])) {
                $this->gone($id, $seam);

                continue;
            }
            if ($problems !== [] || $platforms === null) {
                continue;
            }
            if ($cell['recorded_against'] !== $digests[$seam]) {
                $this->find('stale_evidence', $id, 'row_changed', $cell['recorded_against'], $digests[$seam]);
            }
            $cells[$id] = $cell;
        }

        return $cells;
    }

    /**
     * Read each bundled pack's conformance file into records by catalogue row and language. A file that is unreadable,
     * of another schema version or malformed is reported for its pack and none of its records are used. A record that
     * is incomplete, names an unsupported language, status or invariant, ran without an executable adapter, or claims a
     * pack, pack version, Laravel major, exit code or set of steps its pack and run do not support is reported and never
     * used. An executed record whose pack, shared contract or invariant statements changed since it ran is kept and
     * marked stale.
     *
     * @param  array<string, list<array{id: string, versions: string, pack_version: ?string, steps: list<string>, digest: ?string, conformance: ?array, conformance_error: ?string}>>  $packs
     * @return array<string, list<array>> Records by "row/language", sorted by record ID and pack.
     */
    private function evidence(array $packs, array $rows): array
    {
        $evidence = [];
        foreach ($packs as $row => $implementations) {
            foreach ($implementations as $pack) {
                if ($pack['conformance_error'] !== null) {
                    $this->find('unsupported_values', $pack['id'], 'conformance_invalid', 'a JSON object', $pack['conformance_error']);

                    continue;
                }
                $file = $pack['conformance'];
                if ($file === null) {
                    continue;
                }
                if (($file['schema_version'] ?? null) !== self::CONFORMANCE_SCHEMA_VERSION) {
                    $this->find('unsupported_values', $pack['id'], 'conformance_schema_unsupported', self::CONFORMANCE_SCHEMA_VERSION, $file['schema_version'] ?? null);

                    continue;
                }
                if (($file['source_guide_id'] ?? null) !== $row) {
                    $this->find('drift', $pack['id'], 'conformance_row_mismatch', $row, $file['source_guide_id'] ?? null);

                    continue;
                }
                $malformed = self::malformed($file);
                if ($malformed !== []) {
                    $this->find('unsupported_values', $pack['id'], 'conformance_invalid', null, $malformed);

                    continue;
                }
                $contract = SeamGraphRecords::digest(self::sorted($file['contract']));
                $statements = SeamGraphRecords::digest(self::sorted($file['invariants']));
                $invariants = array_column($file['invariants'], 'id');
                $seen = [];
                foreach ($file['variants'] as $position => $record) {
                    $id = $pack['id'].'/'.(is_string($record['id'] ?? null) ? $record['id'] : 'variant#'.$position);
                    if (! is_string($record['id'] ?? null)) {
                        unset($record['id']);
                    }
                    if (isset($seen[$id])) {
                        $this->find('duplicate_ids', $id, 'evidence_duplicate');

                        continue;
                    }
                    $seen[$id] = true;
                    $status = $record['status'] ?? null;
                    $language = $record['language'] ?? null;
                    $executed = in_array($status, ['PASS', 'FAIL'], true);
                    $revision = is_array($record['revision'] ?? null) ? $record['revision'] : null;
                    $named = is_array($record['invariants'] ?? null) ? $record['invariants'] : null;
                    $missing = array_values(array_diff(self::RECORD_FIELDS, array_keys($record)));
                    $problems = array_keys(array_filter([
                        'field_missing' => $missing !== [],
                        'language_unsupported' => ! is_string($language) || ! isset(self::LANGUAGES[$language]),
                        'evidence_status_unsupported' => ! in_array($status, self::EVIDENCE_STATUSES, true),
                        'blocker_required' => ! $executed && ! self::text($record['blocker'] ?? null),
                        'limitation_missing' => ! self::text($record['limitation'] ?? null),
                        'evidence_incomplete' => $executed && ($revision === null || array_diff(self::REVISION_FIELDS, array_keys($revision)) !== []
                            || ! is_string($record['command'] ?? null) || ! is_int($record['exit_code'] ?? null)
                            || preg_match('/\A[a-f0-9]{64}\z/', is_string($record['artifact_sha256'] ?? null) ? $record['artifact_sha256'] : '') !== 1
                            || ! is_array($record['steps'] ?? null) || $record['steps'] === [] || $named === []),
                        'invariant_undefined' => $named === null || array_filter($named, 'is_string') !== $named || array_diff($named, $invariants) !== [],
                        // Only a variant with an executable adapter can run, so no other language can borrow the PHP result, passing or failing.
                        'executed_without_adapter' => $executed && ! ($language === 'php' && $rows[$row]['availability'] === 'executable'),
                        'revision_pack_mismatch' => $executed && ($revision['pack'] ?? null) !== $pack['id'],
                        'pack_version_mismatch' => $executed && ($revision['pack_version'] ?? null) !== $pack['pack_version'],
                        'framework_version_mismatch' => $executed && $language === 'php' && ! self::sameLaravelMajor($record['id'] ?? null, $revision['packages'] ?? null),
                        'pass_exit_nonzero' => $status === 'PASS' && ($record['exit_code'] ?? null) !== 0,
                        'steps_incomplete' => $status === 'PASS' && array_diff($pack['steps'], self::passedSteps($record['steps'] ?? null)) !== [],
                    ]));
                    foreach ($problems as $reason) {
                        $this->find('unsupported_values', $id, $reason, null, $reason === 'field_missing' ? $missing : null);
                    }
                    if ($problems !== []) {
                        continue;
                    }
                    $stale = false;
                    if ($executed) {
                        foreach (['pack_sha256' => [$pack['digest'], 'pack_changed'], 'contract_sha256' => [$contract, 'contract_changed'],
                            'invariants_sha256' => [$statements, 'invariants_changed']] as $key => [$current, $reason]) {
                            if ($revision[$key] !== $current) {
                                $this->find('stale_evidence', $id, $reason, $revision[$key], $current);
                                $stale = true;
                            }
                        }
                    }
                    $evidence[$row.'/'.$language][] = [...$record, 'pack' => $pack['id'], 'stale' => $stale];
                }
            }
        }

        return array_map(function (array $records): array {
            usort($records, fn (array $left, array $right): int => [$left['id'], $left['pack']] <=> [$right['id'], $right['pack']]);

            return $records;
        }, $evidence);
    }

    /** @return list<string> The top-level keys of a conformance file whose value does not have the shape Molly reads. */
    private static function malformed(array $file): array
    {
        $invariants = $file['invariants'] ?? null;
        $variants = $file['variants'] ?? null;

        return array_keys(array_filter([
            'contract' => ! is_array($file['contract'] ?? null) || $file['contract'] === [] || array_is_list($file['contract']),
            'invariants' => ! is_array($invariants) || ! array_is_list($invariants)
                || array_filter($invariants, fn (mixed $invariant): bool => is_array($invariant) && self::text($invariant['id'] ?? null) && self::text($invariant['statement'] ?? null)) !== $invariants
                || count(array_unique(array_column($invariants, 'id'))) !== count($invariants),
            'variants' => ! is_array($variants) || ! array_is_list($variants) || array_filter($variants, 'is_array') !== $variants,
        ]));
    }

    /** The step IDs a record's attempts passed. */
    private static function passedSteps(mixed $steps): array
    {
        return is_array($steps) ? array_column(array_filter($steps, fn (mixed $step): bool => is_array($step) && ($step['state'] ?? null) === 'PASS'
            && is_string($step['step'] ?? null)), 'step') : [];
    }

    /** A PHP record's ID names the Laravel major its recorded laravel/framework version belongs to, as in php:laravel-13:pest. */
    private static function sameLaravelMajor(mixed $id, mixed $packages): bool
    {
        $version = is_array($packages) ? ($packages['laravel/framework'] ?? null) : null;

        return is_string($id) && is_string($version) && preg_match('/\Aphp:laravel-([0-9]+):/', $id, $named) === 1
            && preg_match('/\Av?([0-9]+)\./', $version, $installed) === 1 && $named[1] === $installed[1];
    }

    /**
     * @param  array{families: list<string>, platforms: list<string>, pack: ?array, owner: ?string}  $context
     * @param  list<array>  $evidence  Accepted conformance records for this row and language.
     */
    private function cell(array $row, string $digest, string $language, array $context, ?array $stored, array $evidence): array
    {
        $php = $language === 'php';
        $decision = $stored ?? ($php ? $this->php($row, $context) : $this->unknown($row, $language, $context['owner']));
        $named = $decision['variant'];
        $variant = $named === null ? null : ['id' => self::variantId($language, $named), 'language' => $language, 'framework' => $named['framework'],
            'runtime' => $named['runtime'], 'version' => $named['version'], 'platforms' => $named['platforms'], 'pack' => $named['pack'] ?? null];
        $implementation = $php ? $row['availability'] : 'not_implemented';
        $verification = $php ? $row['verification_state'] : 'NOT_RUN';
        $stale = $stored !== null && $stored['recorded_against'] !== $digest;
        // A cell is closed when it is adjudicated as having no equivalent, or claimed, executable and verified. Every other cell gets an action.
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
            default => $decision['owner'],
        };

        return ['id' => $row['source_guide_id'].'/'.$language, 'source_guide_id' => $row['source_guide_id'], 'language' => $language,
            'families' => $context['families'], 'disposition' => $decision['disposition'],
            'mapping' => match (true) {
                $decision['disposition'] !== 'unknown' => 'mapped',
                $variant !== null => 'candidate',
                default => 'unmapped',
            },
            'implementation' => $implementation, 'verification' => $verification, 'evidence' => $evidence, 'owner' => $decision['owner'],
            'rationale' => $decision['rationale'], 'variant' => $variant, 'native_capability' => $decision['native_capability'],
            'upstream_reference' => $decision['upstream_reference'], 'evidence_gap' => $decision['evidence_gap'],
            'decided_in' => $decision['decided_in'], 'source' => $stored !== null ? 'adjudication' : ($php ? 'catalogue' : 'none'),
            'recorded_against' => $stored['recorded_against'] ?? ($php ? $digest : null), 'stale' => $stale,
            'next_action' => $next, 'tracked_by' => $tracked];
    }

    /**
     * A PHP cell is native when the catalogue pins a PHP upstream test for it. Its version is the bundled pack's package
     * constraint when a pack implements the row, otherwise the pinned upstream commit. The upstream test stays the reference.
     */
    private function php(array $row, array $context): array
    {
        $package = self::package($row);
        $common = ['owner' => $row['parent'], 'decided_in' => $row['source_guide_id'], 'upstream_reference' => $row['upstream_test']];
        if (! str_ends_with((string) parse_url($row['upstream_test'], PHP_URL_PATH), '.php')) {
            return [...$common, 'disposition' => 'unknown', 'native_capability' => null, 'variant' => null,
                'rationale' => "The pinned upstream test for {$row['name']} is not a PHP file, so the catalogue does not establish a PHP disposition.",
                'evidence_gap' => 'A person must record the PHP disposition with a PHP upstream reference.'];
        }
        $pack = $context['pack'];
        $version = $pack['versions'] ?? (preg_match('~/blob/([0-9a-f]{40})/~', $row['upstream_test'], $match) ? $match[1] : null);

        return [...$common, 'disposition' => 'native', 'native_capability' => $package.': '.$row['name'],
            'rationale' => "Catalogue guide {$row['source_guide_id']} defines {$row['name']} in {$package} and pins its upstream PHP test."
                .($pack === null ? '' : " Pack {$pack['id']} supports {$package} {$pack['versions']}."),
            'evidence_gap' => $version === null ? 'The upstream test URL names no commit and no bundled pack names a version.' : null,
            'variant' => ['framework' => $package, 'runtime' => 'php', 'version' => $version, 'platforms' => $context['platforms'], 'pack' => $pack['id'] ?? null]];
    }

    private function unknown(array $row, string $language, ?string $owner): array
    {
        $name = self::LANGUAGES[$language];

        return ['owner' => $owner, 'decided_in' => null, 'disposition' => 'unknown', 'native_capability' => null,
            'upstream_reference' => null, 'variant' => null, 'evidence_gap' => "No upstream {$name} reference is recorded.",
            'rationale' => "No {$name} reference has been reviewed for {$row['name']}. Molly does not infer an equivalent from the PHP behavior."];
    }

    private function counts(array $rows, array $cells): array
    {
        $core = count(array_filter($rows, fn (array $row): bool => self::package($row) === self::CORE_PACKAGE));
        $tally = fn (array $cells): array => [
            'disposition' => self::tally($cells, 'disposition', self::DISPOSITIONS), 'mapping' => self::tally($cells, 'mapping', self::MAPPING),
            'implementation' => self::tally($cells, 'implementation', self::IMPLEMENTATION), 'verification' => self::tally($cells, 'verification', self::VERIFICATION)];
        $languages = [];
        foreach (array_keys(self::LANGUAGES) as $language) {
            $languages[$language] = $tally(array_filter($cells, fn (array $cell): bool => $cell['language'] === $language));
        }

        return ['rows' => count($rows), 'core' => $core, 'ecosystem' => count($rows) - $core, 'languages' => count(self::LANGUAGES),
            'cells' => count($cells), ...$tally($cells), 'by_language' => $languages];
    }

    /** Count values in a fixed key order. A value outside it was already reported and is appended. */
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
                'seams' => array_keys(array_filter($seams, fn (array $members): bool => in_array($id, $members, true))),
                'primary' => count(array_filter($seams, fn (array $members): bool => ($members[0] ?? null) === $id)), 'variants' => array_keys($variants)];
        }
        usort($rows, fn (array $left, array $right): int => strcmp($left['id'], $right['id']));

        return $rows;
    }

    private function provenance(array $rows, array $digests, array $seams, array $platforms, array $packs): array
    {
        return array_values(array_map(fn (array $row): array => ['id' => $row['source_guide_id'], 'name' => $row['name'],
            'package' => self::package($row), 'layer' => current(array_filter($row['labels'], fn (string $label): bool => ! str_starts_with($label, 'package:'))) ?: null,
            'core' => self::package($row) === self::CORE_PACKAGE, 'guide_url' => $row['guide_url'], 'upstream_test' => $row['upstream_test'],
            'tickets' => ['parent' => $row['parent'], 'generator' => $row['generator'], 'verification' => $row['verification']],
            'packs' => array_column($packs[$row['source_guide_id']] ?? [], 'id'), 'families' => $seams[$row['source_guide_id']] ?? [],
            'platforms' => $platforms[self::package($row)] ?? [], 'row_sha256' => $digests[$row['source_guide_id']]], $rows));
    }

    /**
     * One queue per primary family and language. Each open cell appears once, under its first family, as a cell ID.
     * `issues` counts the existing issues that already track the queue's cells.
     */
    private function queues(array $cells): array
    {
        $queues = [];
        foreach ($cells as $cell) {
            if ($cell['next_action'] === null) {
                continue;
            }
            $key = ($cell['families'][0] ?? 'unclassified').'/'.$cell['language'];
            $queues[$key] ??= ['id' => $key, 'family' => $cell['families'][0] ?? null, 'language' => $cell['language'],
                'actions' => array_fill_keys(self::ACTIONS, 0), 'issues' => [], 'cells' => []];
            $queues[$key]['actions'][$cell['next_action']]++;
            $issue = $cell['tracked_by'] ?? 'untracked';
            $queues[$key]['issues'][$issue] = ($queues[$key]['issues'][$issue] ?? 0) + 1;
            $queues[$key]['cells'][] = $cell['id'];
        }
        ksort($queues, SORT_STRING);

        return array_values(array_map(function (array $queue): array {
            uksort($queue['issues'], 'strnatcmp');

            return $queue;
        }, $queues));
    }

    /** A decision names a catalogue ID with no projected row. A refused row was already reported, so only a missing one is drift. */
    private function gone(string $id, string $row): void
    {
        if (! isset($this->refused[$row])) {
            $this->find('drift', $id, 'removed_or_renamed', null, $row === $id ? null : $row);
        }
    }

    private function find(string $check, string $id, string $reason, mixed $expected = null, mixed $observed = null): void
    {
        $this->findings[$check][] = ['id' => $id, 'reason' => $reason, 'expected' => $expected, 'observed' => $observed];
    }

    private static function text(mixed $value): bool
    {
        return is_string($value) && trim($value) !== '';
    }

    private static function issue(mixed $value): bool
    {
        return is_string($value) && preg_match(self::ISSUE, $value) === 1;
    }

    private static function package(array $row): ?string
    {
        $label = current(array_filter(is_array($row['labels'] ?? null) ? $row['labels'] : [], fn (mixed $label): bool => is_string($label) && str_starts_with($label, 'package:')));

        return $label === false ? null : substr($label, strlen('package:'));
    }

    /** Sort map keys at every depth. Lists keep their order. */
    private static function sorted(mixed $value): mixed
    {
        if (! is_array($value)) {
            return $value;
        }
        if (! array_is_list($value)) {
            ksort($value, SORT_STRING);
        }

        return array_map(self::sorted(...), $value);
    }

    private static function variantId(string $language, array $variant): string
    {
        return implode(':', [$language, $variant['framework'] ?? 'unspecified', $variant['runtime'] ?? 'unspecified',
            $variant['version'] ?? 'unpinned', implode('+', $variant['platforms'] ?? []) ?: 'unspecified']);
    }
}
