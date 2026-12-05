<?php

namespace Sifrious\Molly\Seams;

use Sifrious\Molly\Knowledge\GraphEdge;
use Sifrious\Molly\Knowledge\GraphNode;
use Sifrious\Molly\Knowledge\GraphSnapshot;
use Sifrious\Molly\Knowledge\GraphSource;

/**
 * Project saved seam records into one sorted graph where every node and edge names its source.
 * The caller reads files and the database; this class only decides what those records establish.
 */
final class SeamGraph
{
    public const SCHEMA_VERSION = 1;

    public const MAX_ATTEMPTS = 200;

    public const MAX_FINDINGS = 500;

    public const RELATIONS = ['attempt_of', 'contains', 'declared_in', 'found_in', 'implements', 'instance_of', 'mutates', 'prerequisite', 'reported_by', 'requires', 'targets', 'verifies'];

    public const UNSUPPORTED_RELATIONS = ['calls', 'dataflow', 'side_effects'];

    private const NAMESPACE = 'seams';

    private const VERSION = 'seam-graph-1';

    private const CATALOGUE = 'resources/seams/catalogue.json';

    /** @var array<string, GraphSource> */
    private array $sources = [];

    /** @var array<string, GraphNode> */
    private array $nodes = [];

    /** @var array<string, GraphEdge> */
    private array $edges = [];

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
        [$catalogueDigest, $coverage] = $this->catalogue($input['catalogue'], $packs);
        $coverage = ['catalogue' => $coverage, 'relations' => [...array_fill_keys(self::RELATIONS, 'computed'), ...array_fill_keys(self::UNSUPPORTED_RELATIONS, 'unsupported')],
            'unsupported_reason' => 'No call, side-effect or dataflow analyzer feeds this projection. Those relations are absent, not empty.', 'revision' => null];
        $inputs = ['catalogue_sha256' => $catalogueDigest, 'lock_sha256' => $input['lock']['sha256'],
            'packs' => array_map(fn (array $pack): ?string => $pack['digest'], $packs), 'revision' => null];
        if ($input['revision'] !== null) {
            $coverage['revision'] = $this->revision($input['revision'], $packs);
            $inputs['revision'] = ['id' => $input['revision']['inspection']['revision_id'], 'digest' => $input['revision']['inspection']['revision_digest'],
                'results_sha256' => $input['revision']['results_sha256'], 'candidate_tree_digest' => $input['revision']['freshness']['candidate_tree_digest']];
        }
        $snapshot = new GraphSnapshot(self::NAMESPACE, self::VERSION, $this->sorted($this->sources), $this->sorted($this->nodes), $this->sorted($this->edges));

        return ['schema_version' => self::SCHEMA_VERSION, 'namespace' => self::NAMESPACE, 'version' => self::VERSION,
            'input_digest' => self::digest($inputs), 'inputs' => $inputs, 'inference_calls' => 0, 'coverage' => $coverage,
            'freshness' => $input['revision']['freshness'] ?? null, 'limits' => ['attempts' => self::MAX_ATTEMPTS, 'findings' => self::MAX_FINDINGS],
            ...$this->serialize($snapshot)];
    }

    /**
     * Executable capability comes from a loadable pack whose adapter is registered, never from catalogue text.
     *
     * @return array<string, array{digest: ?string, guide: ?string, capability: string, node: string, source: string}>
     */
    private function packs(array $rows, array $adapters, array $lock): array
    {
        $lockSource = $this->source('lockfile', 'composer.lock', 'Workspace composer.lock', $lock['sha256']);
        $packs = [];
        foreach ($rows as $row) {
            $source = $this->source('pack', $row['id'], 'Seam pack '.$row['id'], $row['digest'] ?? null, location: $row['location'] ?? null);
            $manifest = $row['manifest'] ?? null;
            [$capability, $reason] = match (true) {
                isset($row['error']) => ['pack_unavailable', $row['error']['code']],
                ! in_array($manifest['adapter'], $adapters, true) => ['adapter_unregistered', 'HANDLER_UNAVAILABLE'],
                default => ['executable', null],
            };
            $node = $this->node('pack', $row['id'], $row['id'], [$source], [
                'pack_version' => $manifest['pack_version'] ?? null, 'template_version' => $manifest['template_version'] ?? null,
                'adapter' => $manifest['adapter'] ?? null, 'capabilities' => $manifest['capabilities'] ?? [],
                'origin' => $row['source'] ?? null, 'location' => $row['location'] ?? null, 'local_changes' => $row['local_changes'] ?? [],
                'capability' => $capability, 'reason' => $reason, 'error' => $row['error'] ?? null, 'evidence' => 'observed',
            ]);
            if ($manifest !== null) {
                $name = $manifest['package']['name'];
                $package = $this->node('package', $name, $name, [$lockSource], ['locked_version' => $lock['packages'][$name] ?? null, 'evidence' => 'observed']);
                $this->edge('requires', $node, $package, [$source, $lockSource], ['constraint' => $manifest['package']['versions'], 'evidence' => 'declared']);
            }
            $this->steps($row['id'].':', $row['steps'] ?? [], $node, [$source]);
            $packs[$row['id']] = ['digest' => $row['digest'] ?? null, 'guide' => $manifest['source_guide_id'] ?? null,
                'capability' => $capability, 'node' => $node, 'source' => $source];
        }
        ksort($packs, SORT_STRING);

        return $packs;
    }

    /** @return array{0: string, 1: array} */
    private function catalogue(array $catalogue, array $packs): array
    {
        $digest = self::digest($catalogue);
        $source = $this->source('catalogue', self::CATALOGUE, 'Seam catalogue', $digest, ['epic' => $catalogue['epic'] ?? null]);
        $derived = [];
        foreach ($packs as $pack) {
            if ($pack['guide'] !== null && ($derived[$pack['guide']]['capability'] ?? null) !== 'executable') {
                $derived[$pack['guide']] = $pack;
            }
        }
        $coverage = ['entries' => count($catalogue['seams']), 'executable' => 0, 'without_executable_pack' => 0, 'declared_executable' => 0, 'disagreements' => []];
        $known = [];
        foreach ($catalogue['seams'] as $entry) {
            $capability = $derived[$entry['source_guide_id']]['capability'] ?? 'catalogue_only';
            $seam = $this->node('seam', $entry['source_guide_id'], $entry['name'], [$source], $this->seamMetadata($entry, $capability));
            $known[$entry['source_guide_id']] = true;
            if (isset($derived[$entry['source_guide_id']])) {
                $pack = $derived[$entry['source_guide_id']];
                $this->edge('implements', $pack['node'], $seam, [$pack['source'], $source], ['evidence' => 'declared']);
            }
            $coverage[$capability === 'executable' ? 'executable' : 'without_executable_pack']++;
            $declared = $entry['availability'] === 'executable';
            $coverage['declared_executable'] += $declared ? 1 : 0;
            if ($declared !== ($capability === 'executable')) {
                $coverage['disagreements'][] = ['source_guide_id' => $entry['source_guide_id'], 'declared' => $entry['availability'], 'derived' => $capability];
            }
        }
        $coverage['unmapped_packs'] = array_keys(array_filter($packs, fn (array $pack): bool => ! isset($known[$pack['guide'] ?? ''])));

        return [$digest, $coverage];
    }

    private function seamMetadata(array $entry, string $capability): array
    {
        $labels = $entry['labels'] ?? [];
        $package = current(array_filter($labels, fn (string $label): bool => str_starts_with($label, 'package:'))) ?: null;

        return ['source_guide_id' => $entry['source_guide_id'], 'guide_url' => $entry['guide_url'], 'upstream_test' => $entry['upstream_test'],
            'package' => $package === null ? null : substr($package, strlen('package:')),
            'layer' => current(array_filter($labels, fn (string $label): bool => ! str_starts_with($label, 'package:'))) ?: null,
            'tickets' => ['parent' => $entry['parent'], 'generator' => $entry['generator'], 'verification' => $entry['verification']],
            'declared' => ['availability' => $entry['availability'], 'verification_state' => $entry['verification_state']],
            'capability' => $capability, 'evidence' => 'declared'];
    }

    /**
     * @param  list<array{id: string, handler: string, after: list<string>}>  $steps
     * @param  ?array<string, array>  $results  Saved results for a revision; null for a pack's template plan.
     * @return array<string, string>
     */
    private function steps(string $prefix, array $steps, string $parent, array $sources, ?array $results = null, bool $current = true): array
    {
        $ids = [];
        foreach ($steps as $position => $step) {
            $meta = ['step_id' => $step['id'], 'position' => $position, 'handler' => $step['handler'], 'required' => in_array($step['id'], SeamSteps::REQUIRED, true)];
            if ($results !== null) {
                $result = $results[$step['id']] ?? null;
                $meta += ['state' => $result['state'] ?? 'NOT_RUN', 'recorded' => $result !== null, 'current' => $result === null ? null : $current,
                    'attempt_id' => $result['attempt_id'] ?? null, 'error' => $result['error']['code'] ?? null,
                    'duration_ms' => $result['duration_ms'] ?? null, 'artifacts' => count($result['artifacts'] ?? []), 'evidence' => $result === null ? null : 'runtime'];
            }
            $ids[$step['id']] = $this->node($results === null ? 'step' : 'plan_step', $prefix.$step['id'], $step['id'], $sources, $meta);
            $this->edge('contains', $parent, $ids[$step['id']], $sources, ['evidence' => 'declared']);
            foreach ($step['after'] as $after) {
                $this->edge('prerequisite', $ids[$step['id']], $ids[$after], $sources, ['evidence' => 'declared']);
            }
        }

        return $ids;
    }

    private function revision(array $input, array $packs): array
    {
        $inspection = $input['inspection'];
        $contract = $input['contract'];
        $id = $inspection['revision_id'];
        $source = $this->source('revision', $id, 'Seam revision '.$inspection['revision'], $inspection['revision_digest'], ['results_sha256' => $input['results_sha256']]);
        $node = $this->node('revision', $id, $contract['name'].' revision '.$inspection['revision'], [$source], [
            'number' => $inspection['revision'], 'status' => $inspection['status'], 'completed' => $inspection['completed'],
            'plan_id' => $inspection['plan_id'], 'task_id' => $inspection['task_id'], 'blockers' => $inspection['blockers'],
            'allowed_actions' => $inspection['allowed_actions'], 'frozen_pack_digest' => $input['pack_digest'],
            'verification_path' => $contract['verification_path'] ?? 'red',
            'historical_red' => $inspection['results']['pre']['expected']['historical_red'] ?? null, 'evidence' => 'runtime',
        ]);
        if (isset($packs[$inspection['seam_id']])) {
            $this->edge('instance_of', $node, $packs[$inspection['seam_id']]['node'], [$source],
                ['pack_changed' => $packs[$inspection['seam_id']]['digest'] !== $input['pack_digest'], 'evidence' => 'observed']);
        }
        $files = $this->files($contract, $input, $node, [$source]);
        $cases = $this->cases($id, $contract, $files[$contract['test_path']], $node, [$source]);
        $this->control($id, $contract, $files, $cases, $node, [$source]);
        $steps = $this->steps($id.':', $input['steps'], $node, [$source], $inspection['results'], $input['freshness']['status'] === 'current');
        $states = array_count_values(array_map(fn (array $step): string => $inspection['results'][$step['id']]['state'] ?? 'NOT_RUN', $input['steps']));
        ksort($states);

        return ['steps' => count($input['steps']), 'states' => $states, ...$this->attempts($input['attempts'], $steps, $node, $files)];
    }

    /** @return array<string, string> */
    private function files(array $contract, array $input, string $revision, array $sources): array
    {
        $baseline = $input['baseline_files'];
        $candidate = $input['candidate_files'];
        $files = [];
        foreach ([...$contract['production_paths'], $contract['test_path']] as $path) {
            $test = $path === $contract['test_path'];
            $files[$path] = $this->node('file', $path, $path, $sources, ['path' => $path, 'role' => $test ? 'protected_test' : 'production',
                'baseline_sha256' => $baseline[$path] ?? null, 'current_sha256' => $candidate === null ? null : ($candidate[$path] ?? null),
                'frozen_test_sha256' => $test ? $input['test_sha256'] : null,
                'changed_since_baseline' => $candidate === null || $test ? null : ($baseline[$path] ?? null) !== ($candidate[$path] ?? null),
                'evidence' => 'observed']);
            $this->edge('contains', $revision, $files[$path], $sources, ['evidence' => 'declared']);
        }
        $target = $input['target'];
        $symbolSources = $target['sha256'] === null ? $sources : [$this->source('source_file', $contract['path'], $contract['path'], $target['sha256'])];
        $span = $target['contents'] === null ? ['resolution' => $target['reason'], 'start_line' => null, 'end_line' => null]
            : DeclarationSpan::find($target['contents'], $contract['symbol']);
        $symbol = $this->node('symbol', $contract['symbol'], $contract['symbol'], $symbolSources, [
            'path' => $contract['path'], 'target_state' => $contract['target_state'], ...$span,
            'rule' => DeclarationSpan::RULE, 'evidence' => $span['start_line'] === null ? null : 'syntax']);
        $this->edge('targets', $revision, $symbol, $sources, ['evidence' => 'declared']);
        $this->edge('declared_in', $symbol, $files[$contract['path']], $symbolSources, ['evidence' => $span['start_line'] === null ? 'declared' : 'syntax']);

        return $files;
    }

    /** @return array<string, string> */
    private function cases(string $revision, array $contract, string $test, string $parent, array $sources): array
    {
        $cases = [];
        foreach ($contract['cases'] as $case) {
            $cases[$case['id']] = $this->node('case', $revision.':'.$case['id'], $case['description'], $sources, [
                'case_id' => $case['id'], 'request' => array_diff_key($case, array_flip(['id', 'description', 'expected', 'before'])),
                'expected' => $case['expected'], 'before' => $case['before'], 'evidence' => 'declared']);
            $this->edge('contains', $parent, $cases[$case['id']], $sources, ['evidence' => 'declared']);
            $this->edge('verifies', $test, $cases[$case['id']], $sources, ['evidence' => 'declared']);
        }

        return $cases;
    }

    private function control(string $revision, array $contract, array $files, array $cases, string $parent, array $sources): void
    {
        $control = $contract['negative_control'];
        $node = $this->node('negative_control', $revision, 'Negative control for '.$control['case_id'], $sources, [
            'path' => $control['path'], 'find' => $control['find'], 'replace' => $control['replace'], 'case_id' => $control['case_id'], 'evidence' => 'declared']);
        $this->edge('contains', $parent, $node, $sources, ['evidence' => 'declared']);
        $this->edge('mutates', $node, $files[$control['path']], $sources, ['evidence' => 'declared']);
        $this->edge('verifies', $node, $cases[$control['case_id']], $sources, ['evidence' => 'declared']);
    }

    private function attempts(array $attempts, array $steps, string $revision, array $files): array
    {
        $counts = ['attempts' => 0, 'attempts_truncated' => count($attempts) > self::MAX_ATTEMPTS, 'reviews' => 0,
            'findings' => 0, 'rejected_findings' => 0, 'findings_truncated' => false];
        foreach (array_slice($attempts, 0, self::MAX_ATTEMPTS) as $attempt) {
            $report = is_array($attempt['report'] ?? null) ? $attempt['report'] : [];
            $source = $this->source('attempt', $attempt['id'], 'Attempt '.$attempt['id'], self::digest($report));
            $step = $report['seam']['step_id'] ?? null;
            $review = is_array($report['review'] ?? null) && $report['review'] !== [] ? $report['review'] : null;
            $node = $this->node('attempt', $attempt['id'], $step === null ? 'Task run' : 'Seam step '.$step, [$source], [
                'status' => $attempt['status'], 'kind' => $step === null ? 'task_run' : 'seam_step', 'step_id' => $step,
                'tarpit_checks' => $review === null ? null : $this->checks($review), 'evidence' => 'runtime']);
            $this->edge('attempt_of', $node, $step !== null && isset($steps[$step]) ? $steps[$step] : $revision, [$source], ['evidence' => 'runtime']);
            $counts['attempts']++;
            $counts['reviews'] += $review === null ? 0 : 1;
            foreach (is_array($review['findings'] ?? null) ? $review['findings'] : [] as $index => $finding) {
                if ($counts['findings'] >= self::MAX_FINDINGS) {
                    $counts['findings_truncated'] = true;
                    break;
                }
                $counts['findings']++;
                $counts['rejected_findings'] += $this->finding($attempt['id'].':'.$index, is_array($finding) ? $finding : [], $node, $files, [$source]) ? 0 : 1;
            }
        }

        return $counts;
    }

    /** A check the reviewer did not return is reported as not recorded, never as clean. */
    private function checks(array $review): array
    {
        $checks = [];
        foreach (range('A', 'G') as $code) {
            $check = $review['checks'][$code] ?? null;
            $checks[$code] = ['status' => is_array($check) ? ($check['status'] ?? 'not_recorded') : 'not_recorded', 'evidence' => is_array($check) ? ($check['evidence'] ?? null) : null];
        }

        return $checks;
    }

    /** Link a model finding to a file only when it names a file in the revision scope and a positive line. */
    private function finding(string $key, array $finding, string $attempt, array $files, array $sources): bool
    {
        $path = $finding['path'] ?? null;
        $line = $finding['line'] ?? null;
        $reason = match (true) {
            ! is_string($path) || ! isset($files[$path]) => 'path_outside_revision_scope',
            ! is_int($line) || $line < 1 => 'line_invalid',
            default => null,
        };
        $node = $this->node('finding', $key, ($finding['code'] ?? '?').': '.($finding['problem'] ?? ''), $sources, [
            'code' => $finding['code'] ?? null, 'classification' => $finding['classification'] ?? null, 'severity' => $finding['severity'] ?? null,
            'path' => $path, 'line' => $line, 'problem' => $finding['problem'] ?? null, 'recommendation' => $finding['recommendation'] ?? null,
            'reference' => $reason === null ? 'accepted' : 'rejected', 'reason' => $reason, 'evidence' => 'model']);
        $this->edge('reported_by', $node, $attempt, $sources, ['evidence' => 'runtime']);
        if ($reason === null) {
            $this->edge('found_in', $node, $files[$path], $sources, ['line' => $line, 'evidence' => 'model']);
        }

        return $reason === null;
    }

    private static function digest(array $value): string
    {
        return hash('sha256', json_encode($value, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE));
    }

    private function source(string $type, string $key, string $title, ?string $digest, array $metadata = [], ?string $location = null): string
    {
        $source = new GraphSource(self::NAMESPACE, self::VERSION, $type, $key, $title, $location ?? $key, null, $digest, $metadata);
        $this->sources[$source->id()] ??= $source;

        return $source->id();
    }

    private function node(string $type, string $key, string $label, array $sources, array $metadata): string
    {
        $node = new GraphNode(self::NAMESPACE, self::VERSION, $type, $key, $label, array_values(array_unique($sources)), $metadata);
        $this->nodes[$node->id()] ??= $node;

        return $node->id();
    }

    private function edge(string $relation, string $from, string $to, array $sources, array $metadata): void
    {
        $edge = new GraphEdge(self::NAMESPACE, self::VERSION, $relation, $from, $to, array_values(array_unique($sources)), $metadata);
        $this->edges[$edge->id()] ??= $edge;
    }

    /**
     * @template T
     *
     * @param  array<string, T>  $records
     * @return list<T>
     */
    private function sorted(array $records): array
    {
        ksort($records, SORT_STRING);

        return array_values($records);
    }

    /** Add each record's stable ID so edges can be resolved without recomputing hashes. */
    private function serialize(GraphSnapshot $snapshot): array
    {
        $payload = $snapshot->toArray();
        $rows = [];
        foreach (['sources' => $snapshot->sources, 'nodes' => $snapshot->nodes, 'edges' => $snapshot->edges] as $kind => $records) {
            $rows[$kind] = [];
            foreach ($records as $index => $record) {
                $row = $payload[$kind][$index];
                unset($row['namespace'], $row['version']);
                $rows[$kind][] = ['id' => $record->id(), ...$row];
            }
        }

        return $rows;
    }
}
