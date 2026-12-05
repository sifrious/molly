<?php

namespace Sifrious\Molly\Seams;

/**
 * Project saved seam records into one sorted graph where every node and edge names its source.
 * The caller reads files and the database; this class only decides what those records establish.
 */
final class SeamGraph
{
    public const SCHEMA_VERSION = 1;

    public const MAX_ATTEMPTS = 200;

    public const MAX_FINDINGS = 500;

    public const CATALOGUE_RELATIONS = ['contains', 'implements', 'prerequisite', 'requires'];

    public const REVISION_RELATIONS = ['attempt_of', 'declared_in', 'found_in', 'instance_of', 'mutates', 'reported_by', 'targets', 'verifies'];

    public const UNSUPPORTED_RELATIONS = ['calls', 'dataflow', 'side_effects'];

    private const NAMESPACE = 'seams';

    private const VERSION = 'seam-graph-1';

    private const CATALOGUE = 'resources/seams/catalogue.json';

    private SeamGraphRecords $records;

    private function __construct()
    {
        $this->records = new SeamGraphRecords(self::NAMESPACE, self::VERSION);
    }

    /**
     * @param  array{catalogue: array, packs: list<array>, adapters: list<string>, lock: array{packages: array<string, string>, sha256: ?string}, revision: ?array}  $input
     */
    public static function project(array $input): array
    {
        return (new self)->build($input);
    }

    private function build(array $input): array
    {
        $packs = $this->packs($input['packs'], $input['adapters'], $input['lock']);
        $catalogue = $this->catalogue($input['catalogue'], $packs);
        $revision = $input['revision'];
        $relations = [...array_fill_keys(self::CATALOGUE_RELATIONS, 'computed'), ...array_fill_keys(self::REVISION_RELATIONS, match (true) {
            $revision === null => 'not_requested',
            $revision['inspection'] === null => 'not_projected',
            default => 'computed',
        }), ...array_fill_keys(self::UNSUPPORTED_RELATIONS, 'unsupported')];
        if ($revision !== null && $revision['inspection'] === null) {
            // A rejected snapshot still has its run records, so attempts and their reviews project; files, cases and steps do not.
            $relations['attempt_of'] = $relations['reported_by'] = 'computed';
        }
        $coverage = ['catalogue' => $catalogue, 'relations' => $relations,
            'unsupported_reason' => 'No call, side-effect or dataflow analyzer feeds this projection. Those relations are absent, not empty.', 'revision' => null];
        [$coverage['revision'], $freshness] = $revision === null ? [null, null] : $this->revision($revision, $packs);
        $output = ['schema_version' => self::SCHEMA_VERSION, 'namespace' => self::NAMESPACE, 'version' => self::VERSION, 'coverage' => $coverage, 'freshness' => $freshness, 'limits' => ['attempts' => self::MAX_ATTEMPTS, 'findings' => self::MAX_FINDINGS],
            ...$this->records->serialize()];

        // The digest covers the whole result, so any change a client could see changes it.
        return ['digest' => SeamGraphRecords::digest($output), ...$output];
    }

    /**
     * A pack is executable only when the caller could load and validate it and its adapter is registered.
     *
     * @return array<string, array{digest: ?string, guide: ?string, capability: string, reason: ?string, node: string, source: string}>
     */
    private function packs(array $rows, array $adapters, array $lock): array
    {
        $lockSource = $this->records->source('lockfile', 'composer.lock', 'Workspace composer.lock', $lock['sha256']);
        $packs = [];
        foreach ($rows as $row) {
            $source = $this->records->source('pack', $row['id'], 'Seam pack '.$row['id'], $row['digest'] ?? null, location: $row['location'] ?? null);
            $manifest = $row['manifest'] ?? null;
            [$capability, $reason] = match (true) {
                isset($row['error']) => ['pack_unavailable', $row['error']['code']],
                ! in_array($manifest['adapter'], $adapters, true) => ['adapter_unregistered', 'HANDLER_UNAVAILABLE'],
                default => ['executable', null],
            };
            $node = $this->records->node('pack', $row['id'], $row['id'], [$source], [
                'pack_version' => $manifest['pack_version'] ?? null, 'template_version' => $manifest['template_version'] ?? null,
                'adapter' => $manifest['adapter'] ?? null, 'capabilities' => $manifest['capabilities'] ?? [],
                'origin' => $row['source'] ?? null, 'location' => $row['location'] ?? null, 'local_changes' => $row['local_changes'] ?? [],
                'capability' => $capability, 'reason' => $reason, 'error' => $row['error'] ?? null, 'evidence' => 'observed',
            ]);
            if ($manifest !== null) {
                $name = $manifest['package']['name'];
                $package = $this->records->node('package', $name, $name, [$lockSource], ['locked_version' => $lock['packages'][$name] ?? null, 'evidence' => 'observed']);
                $this->records->edge('requires', $node, $package, [$source, $lockSource], ['constraint' => $manifest['package']['versions'], 'evidence' => 'declared']);
            }
            $this->steps($row['id'].':', $row['steps'] ?? [], $node, [$source]);
            $packs[$row['id']] = ['digest' => $row['digest'] ?? null, 'guide' => $manifest['source_guide_id'] ?? $row['guide'] ?? null,
                'capability' => $capability, 'reason' => $reason, 'node' => $node, 'source' => $source];
        }
        ksort($packs, SORT_STRING);

        return $packs;
    }

    /** The catalogue source digest hashes the decoded catalogue, so formatting changes to the file do not change it. */
    private function catalogue(array $catalogue, array $packs): array
    {
        $source = $this->records->source('catalogue', self::CATALOGUE, 'Seam catalogue', SeamGraphRecords::digest($catalogue), ['epic' => $catalogue['epic'] ?? null]);
        $byGuide = [];
        foreach ($packs as $id => $pack) {
            if ($pack['guide'] !== null) {
                $byGuide[$pack['guide']][$id] = [...$pack, 'id' => $id];
            }
        }
        $seen = [];
        $coverage = ['entries' => 0, 'executable' => 0, 'without_executable_pack' => 0, 'declared_executable' => 0, 'disagreements' => [], 'duplicate_ids' => []];
        foreach ($catalogue['seams'] as $entry) {
            $guide = $entry['source_guide_id'];
            if (isset($seen[$guide])) {
                $coverage['duplicate_ids'][] = $guide;

                continue;
            }
            $seen[$guide] = true;
            // An executable pack decides the seam. Otherwise the first pack by ID says why none can run.
            $candidates = $byGuide[$guide] ?? [];
            $pack = current(array_filter($candidates, fn (array $candidate): bool => $candidate['capability'] === 'executable')) ?: (current($candidates) ?: null);
            $capability = $pack['capability'] ?? 'catalogue_only';
            $seam = $this->records->node('seam', $guide, $entry['name'], [$source], [...$this->seamMetadata($entry),
                'capability' => $capability, 'reason' => $pack['reason'] ?? null, 'pack' => $pack['id'] ?? null]);
            foreach ($candidates as $candidate) {
                $this->records->edge('implements', $candidate['node'], $seam, [$candidate['source'], $source], ['evidence' => 'declared']);
            }
            $coverage['entries']++;
            $coverage[$capability === 'executable' ? 'executable' : 'without_executable_pack']++;
            $declared = $entry['availability'] === 'executable';
            $coverage['declared_executable'] += $declared ? 1 : 0;
            if ($declared !== ($capability === 'executable')) {
                $coverage['disagreements'][] = ['source_guide_id' => $guide, 'declared' => $entry['availability'], 'derived' => $capability];
            }
        }
        $coverage['unmapped_packs'] = array_keys(array_filter($packs, fn (array $pack): bool => ! isset($seen[(string) $pack['guide']])));

        return $coverage;
    }

    private function seamMetadata(array $entry): array
    {
        $labels = $entry['labels'] ?? [];
        $package = current(array_filter($labels, fn (string $label): bool => str_starts_with($label, 'package:'))) ?: null;

        return ['source_guide_id' => $entry['source_guide_id'], 'guide_url' => $entry['guide_url'], 'upstream_test' => $entry['upstream_test'],
            'package' => $package === null ? null : substr($package, strlen('package:')),
            'layer' => current(array_filter($labels, fn (string $label): bool => ! str_starts_with($label, 'package:'))) ?: null,
            'tickets' => ['parent' => $entry['parent'], 'generator' => $entry['generator'], 'verification' => $entry['verification']],
            'declared' => ['availability' => $entry['availability'], 'verification_state' => $entry['verification_state']], 'evidence' => 'declared'];
    }

    /**
     * @param  list<array{id: string, handler: string, after: list<string>}>  $steps
     * @param  ?array{results: array, verified: array<string, bool>, fresh: bool}  $saved  Saved results for a revision; null for a pack's template plan.
     * @return array<string, string>
     */
    private function steps(string $prefix, array $steps, string $parent, array $sources, ?array $saved = null): array
    {
        $ids = [];
        foreach ($steps as $position => $step) {
            $meta = ['step_id' => $step['id'], 'position' => $position, 'handler' => $step['handler'], 'required' => in_array($step['id'], SeamSteps::REQUIRED, true), 'evidence' => 'declared'];
            if ($saved !== null) {
                $result = $saved['results'][$step['id']] ?? null;
                $verified = $result === null ? null : ($saved['verified'][$step['id']] ?? false);
                $meta = [...$meta, 'state' => $result['state'] ?? 'NOT_RUN', 'recorded' => $result !== null, 'artifacts_verified' => $verified,
                    'current' => $result === null ? null : $saved['fresh'] && $verified, 'attempt_id' => $result['attempt_id'] ?? null,
                    'error' => $result['error']['code'] ?? null, 'duration_ms' => $result['duration_ms'] ?? null,
                    'artifacts' => count($result['artifacts'] ?? []), 'evidence' => match (true) {
                        $result === null => 'declared',
                        $verified => 'runtime',
                        default => 'observed',
                    }];
            }
            $ids[$step['id']] = $this->records->node($saved === null ? 'step' : 'plan_step', $prefix.$step['id'], $step['id'], $sources, $meta);
            $this->records->edge('contains', $parent, $ids[$step['id']], $sources, ['evidence' => 'declared']);
            foreach ($step['after'] as $after) {
                $this->records->edge('prerequisite', $ids[$step['id']], $ids[$after], $sources, ['evidence' => 'declared']);
            }
        }

        return $ids;
    }

    /** @return array{0: array, 1: array} Revision coverage and freshness. */
    private function revision(array $input, array $packs): array
    {
        $row = $input['row'];
        $inspection = $input['inspection'];
        $id = $row['id'];
        $fresh = $inspection !== null && $inspection['guard_error'] === null;
        $freshness = ['status' => $fresh ? 'current' : 'stale', 'reason' => $inspection === null ? 'SNAPSHOT_DIGEST_MISMATCH' : $inspection['guard_error'],
            'baseline_tree_digest' => $input['baseline_tree_digest'] ?? null, 'candidate_tree_digest' => $inspection['candidate']['tree_digest'] ?? null];
        $source = $this->records->source('revision', $id, 'Seam revision '.$row['number'], $row['digest'], ['results_sha256' => $input['results_sha256']]);
        $contract = $input['contract'] ?? null;
        // Without a verified snapshot Molly cannot evaluate completion, blockers or actions, so they stay null rather than guessed.
        $node = $this->records->node('revision', $id, ($contract['name'] ?? 'Seam').' revision '.$row['number'], [$source], [
            'number' => $row['number'], 'status' => $row['status'], 'completed' => $inspection['completed'] ?? null,
            'plan_id' => $row['plan_id'], 'task_id' => $row['task_id'], 'blockers' => $inspection['blockers'] ?? null,
            'allowed_actions' => $inspection['allowed_actions'] ?? null, 'next_step' => $inspection['next_step'] ?? null,
            'snapshot' => $inspection === null ? 'rejected' : 'verified', 'frozen_pack_digest' => $input['pack_digest'] ?? null,
            // WriteSeamTests and VerifySeamBehavior read a missing verification_path as baseline_red.
            'verification_path' => $contract === null ? null : ($contract['verification_path'] ?? 'baseline_red'),
            'historical_red' => $input['results']['pre']['expected']['historical_red'] ?? null, 'evidence' => 'observed',
        ]);
        if ($inspection === null) {
            return [['snapshot' => 'rejected', 'steps' => 0, 'states' => [], ...$this->attempts($input['attempts'], $input['attempts_total'], [], $node, null)], $freshness];
        }
        if (isset($packs[$row['seam_id']])) {
            $this->records->edge('instance_of', $node, $packs[$row['seam_id']]['node'], [$source],
                ['pack_changed' => $packs[$row['seam_id']]['digest'] !== $input['pack_digest'], 'evidence' => 'observed']);
        }
        $files = $this->files($contract, $input, $node, [$source]);
        $cases = $this->cases($id, $contract, $files[$contract['test_path']], $node, [$source]);
        $this->control($id, $contract['negative_control'], $files, $cases, $node, [$source]);
        $steps = $this->steps($id.':', $input['steps'], $node, [$source], ['results' => $input['results'], 'verified' => $input['artifacts_verified'], 'fresh' => $fresh]);
        $states = array_count_values(array_map(fn (array $step): string => $input['results'][$step['id']]['state'] ?? 'NOT_RUN', $input['steps']));
        ksort($states);

        return [['snapshot' => 'verified', 'steps' => count($input['steps']), 'states' => $states,
            ...$this->attempts($input['attempts'], $input['attempts_total'], $steps, $node, $files)], $freshness];
    }

    /** @return array<string, string> */
    private function files(array $contract, array $input, string $revision, array $sources): array
    {
        $files = [];
        foreach ([...$contract['production_paths'], $contract['test_path']] as $path) {
            $test = $path === $contract['test_path'];
            $baseline = $test ? $input['test_sha256'] : ($input['baseline_files'][$path] ?? null);
            $current = $test ? $input['test_current_sha256'] : ($input['inspection']['candidate']['files'][$path] ?? null);
            $known = $test || $input['inspection']['candidate'] !== null;
            $files[$path] = $this->records->node('file', $path, $path, $sources, ['path' => $path, 'role' => $test ? 'protected_test' : 'production',
                'baseline_sha256' => $baseline, 'current_sha256' => $known ? $current : null,
                // A protected test that is not written yet has no current hash; that is unknown, not a change.
                'changed_since_baseline' => ! $known || ($test && $current === null) ? null : $baseline !== $current, 'evidence' => 'observed']);
            $this->records->edge('contains', $revision, $files[$path], $sources, ['evidence' => 'declared']);
        }
        $target = $input['target'];
        $symbolSources = $target['sha256'] === null ? $sources : [$this->records->source('source_file', $contract['path'], $contract['path'], $target['sha256'])];
        $span = $target['contents'] === null ? ['resolution' => $target['reason'], 'start_line' => null, 'end_line' => null]
            : DeclarationSpan::find($target['contents'], $contract['symbol']);
        $symbol = $this->records->node('symbol', $contract['symbol'], $contract['symbol'], $symbolSources, [
            'path' => $contract['path'], 'target_state' => $contract['target_state'], ...$span,
            'rule' => DeclarationSpan::RULE, 'evidence' => $span['start_line'] === null ? 'declared' : 'syntax']);
        $this->records->edge('targets', $revision, $symbol, $sources, ['evidence' => 'declared']);
        if (isset($files[$contract['path']])) {
            $this->records->edge('declared_in', $symbol, $files[$contract['path']], $symbolSources, ['evidence' => $span['start_line'] === null ? 'declared' : 'syntax']);
        }

        return $files;
    }

    /** @return array<string, string> */
    private function cases(string $revision, array $contract, string $test, string $parent, array $sources): array
    {
        $cases = [];
        foreach (array_values($contract['cases']) as $position => $case) {
            $cases[$case['id']] = $this->records->node('case', $revision.':'.$case['id'], $case['description'], $sources, [
                'case_id' => $case['id'], 'position' => $position, 'request' => array_diff_key($case, array_flip(['id', 'description', 'expected', 'before'])),
                'expected' => $case['expected'], 'before' => $case['before'], 'evidence' => 'declared']);
            $this->records->edge('contains', $parent, $cases[$case['id']], $sources, ['evidence' => 'declared']);
            $this->records->edge('verifies', $test, $cases[$case['id']], $sources, ['evidence' => 'declared']);
        }

        return $cases;
    }

    private function control(string $revision, array $control, array $files, array $cases, string $parent, array $sources): void
    {
        $path = self::text($control['path'] ?? null);
        $case = self::text($control['case_id'] ?? null);
        $reason = match (true) {
            $path === null || ! isset($files[$path]) => 'path_outside_revision_scope',
            $case === null || ! isset($cases[$case]) => 'case_unknown',
            default => null,
        };
        $node = $this->records->node('negative_control', $revision, 'Negative control for '.($case ?? 'unknown case'), $sources, [
            'path' => $path, 'find' => self::text($control['find'] ?? null), 'replace' => self::text($control['replace'] ?? null), 'case_id' => $case,
            'reference' => $reason === null ? 'accepted' : 'rejected', 'reason' => $reason, 'evidence' => 'declared']);
        $this->records->edge('contains', $parent, $node, $sources, ['evidence' => 'declared']);
        if ($reason === null) {
            $this->records->edge('mutates', $node, $files[$path], $sources, ['evidence' => 'declared']);
            $this->records->edge('verifies', $node, $cases[$case], $sources, ['evidence' => 'declared']);
        }
    }

    /**
     * @param  list<array>  $attempts  Newest first, so both caps keep the latest attempts and findings.
     * @param  int  $total  How many attempts the task has, so truncation is stated rather than inferred.
     * @param  array|null  $files  The revision's file nodes by path, or null when a rejected snapshot leaves them unknown.
     */
    private function attempts(array $attempts, int $total, array $steps, string $revision, ?array $files): array
    {
        $kept = array_values(array_slice($attempts, 0, self::MAX_ATTEMPTS));
        $counts = ['attempts' => 0, 'attempts_truncated' => $total > count($kept), 'reviews' => 0,
            'findings' => 0, 'rejected_findings' => 0, 'findings_truncated' => false];
        foreach ($kept as $index => $attempt) {
            // sequence counts from the oldest kept attempt, so it reads in the order Molly recorded them.
            $sequence = count($kept) - 1 - $index;
            $report = is_array($attempt['report'] ?? null) ? $attempt['report'] : [];
            $source = $this->records->source('attempt', $attempt['id'], 'Attempt '.$attempt['id'], SeamGraphRecords::digest($report));
            $step = self::text($report['seam']['step_id'] ?? null);
            $review = is_array($report['review'] ?? null) && $report['review'] !== [] ? $report['review'] : null;
            $node = $this->records->node('attempt', $attempt['id'], $step === null ? 'Task run' : 'Seam step '.$step, [$source], [
                'sequence' => $sequence, 'status' => self::text($attempt['status']), 'kind' => $step === null ? 'task_run' : 'seam_step', 'step_id' => $step,
                'tarpit_checks' => $review === null ? null : ['evidence' => 'model', 'checks' => $this->checks($review)], 'evidence' => 'observed']);
            $this->records->edge('attempt_of', $node, $step !== null && isset($steps[$step]) ? $steps[$step] : $revision, [$source], ['evidence' => 'observed']);
            $counts['attempts']++;
            $counts['reviews'] += $review === null ? 0 : 1;
            foreach (is_array($review['findings'] ?? null) ? $review['findings'] : [] as $position => $finding) {
                if ($counts['findings'] >= self::MAX_FINDINGS) {
                    $counts['findings_truncated'] = true;
                    break;
                }
                $counts['findings']++;
                $counts['rejected_findings'] += $this->finding($attempt['id'].':'.$position, is_array($finding) ? $finding : [], $node, $files, [$source]) ? 0 : 1;
            }
        }

        return $counts;
    }

    /** A check the reviewer did not return is not_recorded and an unknown status is invalid; neither reads as clean. */
    private function checks(array $review): array
    {
        $checks = [];
        foreach (range('A', 'G') as $code) {
            $check = is_array($review['checks'] ?? null) ? ($review['checks'][$code] ?? null) : null;
            $status = is_array($check) ? ($check['status'] ?? null) : null;
            $checks[$code] = ['status' => match (true) {
                $check === null => 'not_recorded',
                in_array($status, ['clean', 'findings'], true) => $status,
                default => 'invalid',
            }, 'evidence' => is_array($check) ? self::text($check['evidence'] ?? null) : null];
        }

        return $checks;
    }

    /** Link a model finding to a file only when it names a file in the revision scope and a positive line. */
    private function finding(string $key, array $finding, string $attempt, ?array $files, array $sources): bool
    {
        $path = self::text($finding['path'] ?? null);
        $line = $finding['line'] ?? null;
        $code = in_array($finding['code'] ?? null, range('A', 'G'), true) ? $finding['code'] : null;
        $reason = match (true) {
            $files === null => 'revision_files_unknown',
            $path === null || ! isset($files[$path]) => 'path_outside_revision_scope',
            ! is_int($line) || $line < 1 => 'line_invalid',
            $code === null => 'code_invalid',
            default => null,
        };
        $problem = self::text($finding['problem'] ?? null);
        $node = $this->records->node('finding', $key, ($code ?? '?').': '.($problem ?? ''), $sources, [
            'code' => $code, 'classification' => self::text($finding['classification'] ?? null), 'severity' => self::text($finding['severity'] ?? null),
            'path' => $path, 'line' => is_int($line) ? $line : null, 'line_verified' => false, 'problem' => $problem,
            'recommendation' => self::text($finding['recommendation'] ?? null), 'reference' => $reason === null ? 'accepted' : 'rejected',
            'reason' => $reason, 'evidence' => 'model']);
        $this->records->edge('reported_by', $node, $attempt, $sources, ['evidence' => 'observed']);
        if ($reason === null) {
            $this->records->edge('found_in', $node, $files[$path], $sources, ['line' => $line, 'evidence' => 'model']);
        }

        return $reason === null;
    }

    private static function text(mixed $value): ?string
    {
        return is_string($value) ? $value : null;
    }
}
