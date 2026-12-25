<?php

namespace Sifrious\Molly\Seams;

/**
 * Turn one SeamGraph result into the sections the seam explorer shows. The same graph gives
 * the same view, and both the text screens and --json read only this array, so they cannot
 * disagree. It reads no file and decides nothing the graph did not already record.
 */
final class SeamGraphView
{
    public const SCHEMA_VERSION = 1;

    /** Handlers whose result needs a person, so the explorer says so instead of implying automation. */
    private const HUMAN = ['seam.lock' => 'Passes only after a person locks the protected test with molly:lock-test --approve.'];

    private const CAPABILITIES = ['executable', 'pack_unavailable', 'adapter_unregistered', 'catalogue_only'];

    /** @var array<string, array> */
    private array $nodes = [];

    /** @var array<string, list<array>> */
    private array $types = [];

    /** @var array<string, array<string, list<string>>> relation => from => to IDs */
    private array $out = [];

    /** @var array<string, array<string, list<string>>> relation => to => from IDs */
    private array $in = [];

    /** @var array<string, array> Edge metadata by relation, from and to */
    private array $edges = [];

    public static function from(array $graph, ?string $seam = null): array
    {
        return (new self($graph))->build($graph, $seam);
    }

    private function __construct(array $graph)
    {
        foreach ($graph['nodes'] as $node) {
            $this->nodes[$node['id']] = $node;
            $this->types[$node['type']][] = $node;
        }
        foreach ($graph['edges'] as $edge) {
            $this->out[$edge['relation']][$edge['from']][] = $edge['to'];
            $this->in[$edge['relation']][$edge['to']][] = $edge['from'];
            $this->edges[$edge['relation'].' '.$edge['from'].' '.$edge['to']] = $edge['metadata'];
        }
    }

    private function build(array $graph, ?string $seam): array
    {
        $revision = $this->revision($graph);

        return ['schema_version' => self::SCHEMA_VERSION, 'graph' => ['digest' => $graph['digest'], 'version' => $graph['version'],
            'schema_version' => $graph['schema_version'], 'scope' => $revision === null ? 'catalogue' : 'revision'],
            'overview' => $this->overview($graph), 'seam' => $seam === null ? null : $this->seam($seam), 'revision' => $revision];
    }

    private function overview(array $graph): array
    {
        $catalogue = $graph['coverage']['catalogue'];
        $capabilities = array_fill_keys(self::CAPABILITIES, 0);
        $withPack = [];
        $byPackage = [];
        foreach ($this->types['seam'] ?? [] as $node) {
            $meta = $node['metadata'];
            $capabilities[$meta['capability']]++;
            if ($meta['pack'] !== null) {
                $withPack[] = ['id' => $node['key'], 'name' => $node['label'], 'package' => $meta['package'], 'pack' => $meta['pack'],
                    'capability' => $meta['capability'], 'reason' => $meta['reason']];
            } else {
                $package = $meta['package'] ?? 'unlabelled';
                $byPackage[$package] = ($byPackage[$package] ?? 0) + 1;
            }
        }
        usort($withPack, fn (array $a, array $b): int => [array_search($a['capability'], self::CAPABILITIES, true), $a['id']]
            <=> [array_search($b['capability'], self::CAPABILITIES, true), $b['id']]);
        uksort($byPackage, fn (string $a, string $b): int => [$byPackage[$b], $a] <=> [$byPackage[$a], $b]);
        $relations = [];
        foreach ($graph['coverage']['relations'] as $relation => $state) {
            $relations[$state][] = $relation;
        }
        ksort($relations);

        return ['entries' => $catalogue['entries'], 'declared_executable' => $catalogue['declared_executable'], 'capabilities' => $capabilities,
            'seams_with_pack' => $withPack, 'catalogue_only_by_package' => array_map(fn (string $package): array => ['package' => $package, 'seams' => $byPackage[$package]], array_keys($byPackage)),
            'disagreements' => $catalogue['disagreements'], 'duplicate_ids' => $catalogue['duplicate_ids'], 'unmapped_packs' => $catalogue['unmapped_packs'],
            'relations' => $relations, 'unsupported_reason' => $graph['coverage']['unsupported_reason'], 'limits' => $graph['limits']];
    }

    private function seam(string $id): array
    {
        $node = $this->find('seam', $id) ?? throw new SeamError('INPUT_INVALID', 'No catalogue seam has this ID. Run molly:seam-explore without --seam to list them.', $id);
        $meta = $node['metadata'];
        // SeamGraph names the pack that decided the seam; any other pack that names the seam is listed by ID.
        $pack = null;
        $others = [];
        foreach ($this->in['implements'][$node['id']] ?? [] as $packId) {
            $packNode = $this->nodes[$packId];
            if ($packNode['key'] !== $meta['pack']) {
                $others[] = $packNode['key'];

                continue;
            }
            $package = $this->first('requires', $packId);
            $pack = ['id' => $packNode['key'], 'origin' => $packNode['metadata']['origin'], 'location' => $packNode['metadata']['location'],
                'pack_version' => $packNode['metadata']['pack_version'], 'template_version' => $packNode['metadata']['template_version'],
                'adapter' => $packNode['metadata']['adapter'], 'capability' => $packNode['metadata']['capability'], 'reason' => $packNode['metadata']['reason'],
                'package' => $package === null ? null : ['name' => $package['key'], 'locked_version' => $package['metadata']['locked_version']],
                'steps' => $this->planSteps($packId, 'step')];
        }
        sort($others);

        return ['id' => $node['key'], 'name' => $node['label'], 'package' => $meta['package'], 'layer' => $meta['layer'],
            'guide_url' => $meta['guide_url'], 'upstream_test' => $meta['upstream_test'], 'tickets' => $meta['tickets'],
            'declared' => $meta['declared'], 'capability' => $meta['capability'], 'reason' => $meta['reason'], 'pack' => $pack, 'other_packs' => $others];
    }

    private function revision(array $graph): ?array
    {
        $node = ($this->types['revision'] ?? [])[0] ?? null;
        if ($node === null) {
            return null;
        }
        $meta = $node['metadata'];
        $freshness = $graph['freshness'];
        $steps = $this->planSteps($node['id'], 'plan_step');
        $next = $meta['next_step'] ?? null;
        foreach ($steps as &$step) {
            $step['state'] = $this->state($step, $next, $freshness['status'] !== 'current');
        }
        unset($step);
        // On baseline_red, PRE passes only when every case failed for missing behavior, so its PASS is the RED proof.
        // A PASS whose evidence is no longer current is shown as a stale proof. VerifySeamBehavior writes
        // historical_red only on already_implemented, where it is false.
        $pre = array_values(array_filter($steps, fn (array $step): bool => $step['id'] === 'pre'))[0] ?? null;
        $red = match (true) {
            $meta['verification_path'] === null => 'unknown',
            $meta['verification_path'] === 'already_implemented' => 'not_claimed',
            ($pre['recorded_state'] ?? null) !== 'PASS' => 'not_proven',
            $pre['state'] === 'passed' => 'proven_by_pre',
            default => 'proof_stale',
        };
        $symbol = ($this->types['symbol'] ?? [])[0] ?? null;
        $control = ($this->types['negative_control'] ?? [])[0] ?? null;
        $pack = $this->first('instance_of', $node['id']);

        return ['id' => $node['key'], 'number' => $meta['number'], 'label' => $node['label'], 'status' => $meta['status'], 'completed' => $meta['completed'],
            'snapshot' => $meta['snapshot'], 'freshness' => $freshness, 'verification_path' => $meta['verification_path'], 'red' => $red, 'historical_red' => $meta['historical_red'],
            'next_step' => $next, 'completion_blockers' => $meta['blockers'], 'allowed_actions' => $meta['allowed_actions'],
            'pack' => $pack === null ? null : ['id' => $pack['key'], 'changed_since_freeze' => $this->edgeMeta('instance_of', $node['id'], $pack['id'])['pack_changed'] ?? null],
            'target' => $symbol === null ? null : ['symbol' => $symbol['key'], 'path' => $symbol['metadata']['path'], 'target_state' => $symbol['metadata']['target_state'],
                'resolution' => $symbol['metadata']['resolution'], 'start_line' => $symbol['metadata']['start_line'], 'end_line' => $symbol['metadata']['end_line'],
                'rule' => $symbol['metadata']['rule'], 'evidence' => $symbol['metadata']['evidence']],
            'files' => $this->files(),
            'cases' => $this->cases(),
            'negative_control' => $control === null ? null : ['path' => $control['metadata']['path'], 'case_id' => $control['metadata']['case_id'],
                'reference' => $control['metadata']['reference'], 'reason' => $control['metadata']['reason']],
            'steps' => $steps, 'reviews' => $this->reviews(), 'counts' => $graph['coverage']['revision']];
    }

    /** @return list<array> The protected test first, then production files by path. */
    private function files(): array
    {
        $files = array_map(fn (array $file): array => ['path' => $file['key'], 'role' => $file['metadata']['role'], 'before' => $file['metadata']['baseline_sha256'],
            'after' => $file['metadata']['current_sha256'], 'changed' => $file['metadata']['changed_since_baseline']], $this->types['file'] ?? []);
        usort($files, fn (array $a, array $b): int => [$a['role'] !== 'protected_test', $a['path']] <=> [$b['role'] !== 'protected_test', $b['path']]);

        return $files;
    }

    /** @return list<array> Cases in the order the contract lists them. */
    private function cases(): array
    {
        $cases = array_map(fn (array $case): array => ['id' => $case['metadata']['case_id'], 'position' => $case['metadata']['position'], 'description' => $case['label'],
            'tested_by' => array_map(fn (string $id): string => $this->nodes[$id]['key'], array_values(array_filter($this->in['verifies'][$case['id']] ?? [],
                fn (string $id): bool => $this->nodes[$id]['type'] === 'file')))], $this->types['case'] ?? []);
        usort($cases, fn (array $a, array $b): int => $a['position'] <=> $b['position']);

        return $cases;
    }

    /** @return list<array> Steps in plan order with their prerequisites and recorded results. */
    private function planSteps(string $parent, string $type): array
    {
        $steps = [];
        foreach ($this->out['contains'][$parent] ?? [] as $id) {
            $node = $this->nodes[$id];
            if ($node['type'] !== $type) {
                continue;
            }
            $meta = $node['metadata'];
            $step = ['id' => $meta['step_id'], 'position' => $meta['position'], 'handler' => $meta['handler'], 'required' => $meta['required'],
                'after' => array_map(fn (string $to): string => $this->nodes[$to]['metadata']['step_id'], $this->out['prerequisite'][$id] ?? []),
                'needs_person' => self::HUMAN[$meta['handler']] ?? null];
            if ($type === 'plan_step') {
                $step += ['recorded_state' => $meta['state'], 'recorded' => $meta['recorded'], 'current' => $meta['current'],
                    'artifacts' => $meta['artifacts'], 'artifacts_verified' => $meta['artifacts_verified'], 'error' => $meta['error'], 'duration_ms' => $meta['duration_ms'],
                    'attempts' => count($this->in['attempt_of'][$id] ?? []), 'evidence' => $meta['evidence']];
            }
            $steps[] = $step;
        }
        usort($steps, fn (array $a, array $b): int => $a['position'] <=> $b['position']);

        return $steps;
    }

    /**
     * A recorded failure stays failed; other recorded results are stale unless the graph marked them current.
     * ExecuteSeamStep records NOT_RUN for an attempt that could not run, and the revision stays on that step,
     * so a NOT_RUN step is treated like one with no result.
     */
    private function state(array $step, ?string $next, bool $guardFailed): string
    {
        if (! $step['recorded'] || $step['recorded_state'] === 'NOT_RUN') {
            return $step['id'] === $next ? ($guardFailed ? 'blocked' : 'next') : 'not_run';
        }

        return match (true) {
            $step['recorded_state'] === 'FAIL' => 'failed',
            $step['current'] !== true => 'stale',
            $step['recorded_state'] === 'PASS' => 'passed',
            default => 'review_required',
        };
    }

    /** @return list<array> Each attempt that carries a Tarpit review, in the order Molly recorded them, with its checks and findings. */
    private function reviews(): array
    {
        $reviews = [];
        foreach ($this->types['attempt'] ?? [] as $attempt) {
            $checks = $attempt['metadata']['tarpit_checks'];
            if ($checks === null) {
                continue;
            }
            $findings = [];
            foreach ($this->in['reported_by'][$attempt['id']] ?? [] as $id) {
                $meta = $this->nodes[$id]['metadata'];
                $findings[] = ['code' => $meta['code'], 'classification' => $meta['classification'], 'severity' => $meta['severity'], 'path' => $meta['path'],
                    'line' => $meta['line'], 'line_verified' => $meta['line_verified'], 'problem' => $meta['problem'], 'recommendation' => $meta['recommendation'],
                    'reference' => $meta['reference'], 'reason' => $meta['reason']];
            }
            usort($findings, fn (array $a, array $b): int => [$a['code'] ?? '~', $a['path'] ?? '', $a['line'] ?? 0] <=> [$b['code'] ?? '~', $b['path'] ?? '', $b['line'] ?? 0]);
            $reviews[] = ['sequence' => $attempt['metadata']['sequence'] ?? null, 'attempt_id' => $attempt['key'], 'status' => $attempt['metadata']['status'], 'evidence' => $checks['evidence'],
                'checks' => array_map(fn (array $check): string => $check['status'], $checks['checks']), 'findings' => $findings];
        }

        usort($reviews, fn (array $a, array $b): int => [$a['sequence'], $a['attempt_id']] <=> [$b['sequence'], $b['attempt_id']]);

        return $reviews;
    }

    private function find(string $type, string $key): ?array
    {
        foreach ($this->types[$type] ?? [] as $node) {
            if ($node['key'] === $key) {
                return $node;
            }
        }

        return null;
    }

    private function first(string $relation, string $from): ?array
    {
        $to = $this->out[$relation][$from][0] ?? null;

        return $to === null ? null : $this->nodes[$to];
    }

    private function edgeMeta(string $relation, string $from, string $to): array
    {
        return $this->edges[$relation.' '.$from.' '.$to] ?? [];
    }
}
