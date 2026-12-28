<?php

namespace Sifrious\Molly\Factory;

use Sifrious\Molly\Verification\AttemptEvidence;

/**
 * The engineering evidence of one card, from the records of its latest run: which checks apply,
 * the seven Tarpit checks, the Clever measurements before and after, the framework documents and
 * the graph retrieval of the evidence pack, and the locked test with its verification.
 *
 * Every status is the one the record holds. A check that was skipped, refused or never ran is
 * shown as that, never as passed. A value no record holds is shown as missing or unknown. When
 * the card is stale evidence, each recorded result is shown as stale with what it was.
 */
final class FactoryEvidence
{
    public const TARPIT_CHECKS = [
        'A' => 'Derived state',
        'B' => 'I/O and domain decisions',
        'C' => 'Transport policy',
        'D' => 'Hidden ordering',
        'E' => 'Unused abstractions',
        'F' => 'Size, nesting, duplication',
        'G' => 'Caches and dependencies',
    ];

    public const TARPIT_STATUSES = ['passed', 'failed', 'skipped', 'refused', 'stale', 'missing', 'not_executed'];

    /** How a recorded Tarpit status is shown. Anything else is shown as missing. */
    private const TARPIT_RECORDED = ['clean' => 'passed', 'findings' => 'failed', 'skipped' => 'skipped', 'refused' => 'refused', 'not_run' => 'not_executed', 'not_executed' => 'not_executed'];

    private const UNITS = ['_lines' => 'lines', '_files' => 'files', '_ms' => 'ms', '_bytes' => 'bytes', '_percent' => 'percent', '_count' => 'count', '_tokens' => 'tokens'];

    /** The evidence items of a pack that the page lists. The counts cover all of them. */
    private const ITEMS = 40;

    /**
     * The evidence of a saved task, from the report of its latest run.
     *
     * @param  array<string, mixed>  $report  the whole report of the latest run
     * @param  array<string, mixed>|null  $lock  the approved test lock, as Task::testLock() gives it
     * @return array<string, mixed>
     */
    public function ofTask(FactoryCard $card, array $report, ?array $lock): array
    {
        $stale = $card->state === FactoryState::StaleEvidence;
        $outcomes = is_array($report['verification_outcomes'] ?? null) ? $report['verification_outcomes'] : [];
        $verification = is_array($report['verification'] ?? null) ? $report['verification'] : [];
        $baseline = is_array($lock['red_baseline'] ?? null) ? $lock['red_baseline'] : (is_array($report['red_baseline'] ?? null) ? $report['red_baseline'] : null);

        return [
            'applicability' => array_map(fn (string $name, mixed $outcome): array => [
                'check' => $name,
                'applies' => is_string($outcome['policy'] ?? null) ? $outcome['policy'] : 'not_recorded',
                'state' => is_string($outcome['state'] ?? null) ? $outcome['state'] : 'not_recorded',
            ], array_keys($outcomes), $outcomes),
            'tarpit' => $this->tarpit(
                is_array($report['review'] ?? null) ? $report['review'] : null,
                ($outcomes['tarpit']['state'] ?? null) === 'NOT_RUN',
                $stale,
            ),
            'complexity' => $this->complexity($report['complexity_before'] ?? null, $report['complexity_after'] ?? null),
            'retrieval' => [
                'status' => 'not_recorded',
                'reason' => 'A saved task records no evidence pack. Framework documents and graph retrieval are recorded for molly-core runs only.',
                'framework' => null, 'graphs' => [], 'budget' => null, 'selected' => [], 'selectedCount' => 0, 'missing' => [], 'blockers' => [], 'reusable' => [], 'pack' => null,
            ],
            'tests' => [
                'red' => $baseline === null
                    ? ['status' => 'missing', 'classification' => null, 'digest' => null, 'reason' => 'No RED run of the locked test is on record.']
                    : ['status' => 'recorded', 'classification' => $baseline['classification'] ?? null, 'digest' => $baseline['test_digest'] ?? null, 'reason' => $baseline['reason'] ?? null],
                'lock' => $lock === null ? null : ['approvedBy' => $lock['approved_by'] ?? null, 'digest' => $lock['after_digest'] ?? null],
                'green' => [
                    'status' => match (true) {
                        $verification === [] => 'missing',
                        $stale => 'stale',
                        default => (string) ($verification['status'] ?? 'unknown'),
                    },
                    'was' => $stale ? ($verification['status'] ?? null) : null,
                    'commands' => $verification === [] ? [] : [[
                        'command' => self::command($verification['command'] ?? null),
                        'exitStatus' => is_int($verification['exit_code'] ?? null) ? $verification['exit_code'] : null,
                        'ran' => true,
                    ]],
                    'blockers' => array_values(array_filter($report['completion_blockers'] ?? [], is_string(...))),
                    'uncertainty' => [],
                    // AttemptEvidence::counts is the one way to pick the counts out of a report.
                    'counts' => AttemptEvidence::counts($verification),
                ],
                'protected' => is_array($report['protected_test'] ?? null)
                    ? [['path' => $report['protected_test']['path'] ?? null, 'digest' => $report['protected_test']['digest'] ?? null]]
                    : [],
                'citations' => $card->artifacts,
            ],
        ];
    }

    /**
     * The evidence of a molly-core run, from its journal, its task.json and its frozen pack.
     *
     * @param  array<string, mixed>  $task  task.json of the run
     * @param  array{status: string, reason: string|null, pack: array<string, mixed>|null}|null  $pack  the frozen pack as ReadFactoryRecords::evidencePack() read it, or null when the journal froze none
     * @return array<string, mixed>
     */
    public function ofLoop(FactoryCard $card, array $task, LoopJournal $journal, ?array $pack): array
    {
        $stale = $card->state === FactoryState::StaleEvidence;
        $trusted = $journal->integrity !== LoopJournal::CORRUPT;
        $verify = $trusted ? $journal->last('result', 'verify') : null;
        $verdict = is_array($verify['result']['verdict'] ?? null) ? $verify['result']['verdict'] : [];
        $delta = $trusted ? $journal->last('result', 'tarpit_delta') : null;
        $baseline = $trusted ? $journal->last('result', 'tarpit_baseline') : null;
        $commands = array_values(array_filter($verdict['commands'] ?? [], is_array(...)));
        $configured = array_values(array_filter($task['verification'] ?? [], is_array(...)));
        $contract = is_array($task['test_contract'] ?? null) ? $task['test_contract'] : null;
        $locked = $trusted ? $journal->last('test_locked') : null;
        $red = $trusted ? ($journal->last('red_proven') ?? $journal->last('red_not_proven')) : null;

        $applies = [];
        foreach (['verify' => 'Verification commands', 'tarpit_baseline' => 'Tarpit baseline', 'tarpit_delta' => 'Tarpit review of the change', 'route' => 'Routing'] as $command => $label) {
            $ran = $trusted && $journal->last('result', $command) !== null;
            $asked = $trusted && $journal->last('intent', $command) !== null;
            $applies[] = ['check' => $label, 'applies' => $asked || $ran ? 'recorded' : 'not_recorded', 'state' => $ran ? 'ran' : ($asked ? 'started' : 'not_executed')];
        }

        return [
            'applicability' => $applies,
            'tarpit' => $this->tarpit(
                is_array($delta['result']['review'] ?? null) ? $delta['result']['review'] : (is_array($delta['result']['checks'] ?? null) ? $delta['result'] : null),
                $delta === null,
                $stale,
            ),
            'complexity' => $this->complexity($baseline['result']['complexity'] ?? $baseline['result']['measurements'] ?? null, $delta['result']['complexity'] ?? $delta['result']['measurements'] ?? null),
            'retrieval' => $this->retrieval($trusted ? $journal->last('evidence_pack_frozen') : null, $pack),
            'tests' => [
                'red' => match (true) {
                    $red !== null => ['status' => 'recorded', 'classification' => $red['phase'], 'digest' => $red['record_sha256'] ?? null, 'reason' => null],
                    $locked !== null => ['status' => 'recorded', 'classification' => 'test_locked', 'digest' => null, 'reason' => 'The journal records the lock and no RED run.'],
                    default => ['status' => 'missing', 'classification' => null, 'digest' => null, 'reason' => 'The journal records no locked or RED test.'],
                },
                'lock' => $contract === null ? null : ['approvedBy' => $contract['approved_by'] ?? null, 'digest' => null],
                'green' => [
                    'status' => match (true) {
                        ! $trusted => 'missing',
                        $verify === null => 'not_executed',
                        $stale => 'stale',
                        default => (string) ($verdict['outcome'] ?? 'unknown'),
                    },
                    'was' => $stale ? ($verdict['outcome'] ?? null) : null,
                    // Each command with its own exit status. A configured command that did not run has none.
                    'commands' => $commands !== []
                        ? array_map(fn (array $command): array => ['command' => self::command($command['cmd'] ?? null), 'exitStatus' => is_int($command['exit_code'] ?? null) ? $command['exit_code'] : null, 'ran' => true], $commands)
                        : array_map(fn (array $command): array => ['command' => self::command($command['command'] ?? null), 'exitStatus' => null, 'ran' => false], $configured),
                    'counts' => [],
                    'blockers' => array_values(array_filter($verdict['blockers'] ?? [], is_string(...))),
                    'uncertainty' => array_values(array_filter($verdict['uncertainty'] ?? [], is_string(...))),
                ],
                'protected' => array_map(
                    fn (string $path): array => ['path' => $path, 'digest' => $contract['protected_sha256'][$path] ?? null],
                    array_values(array_filter($task['protected'] ?? [], is_string(...))),
                ),
                'citations' => $card->artifacts,
            ],
        ];
    }

    /**
     * All seven checks, each with the status its record holds.
     *
     * @param  array<string, mixed>|null  $review  the saved review with `checks` and `findings`
     * @param  bool  $notRun  whether the records say the review did not run
     * @return array<string, mixed>
     */
    private function tarpit(?array $review, bool $notRun, bool $stale): array
    {
        $recorded = is_array($review['checks'] ?? null) ? $review['checks'] : [];
        $skippedAll = ($review['skipped'] ?? false) === true;
        $checks = [];
        foreach (self::TARPIT_CHECKS as $code => $label) {
            $saved = is_string($recorded[$code]['status'] ?? null) ? $recorded[$code]['status'] : null;
            $status = match (true) {
                $saved !== null => self::TARPIT_RECORDED[$saved] ?? 'missing',
                $skippedAll => 'skipped',
                $review === null && $notRun => 'not_executed',
                default => 'missing',
            };
            $was = null;
            if ($stale && in_array($status, ['passed', 'failed'], true)) {
                [$was, $status] = [$status, 'stale'];
            }
            $checks[] = [
                'code' => $code,
                'label' => $label,
                'status' => $status,
                'was' => $was,
                'evidence' => is_string($recorded[$code]['evidence'] ?? null) ? $recorded[$code]['evidence'] : null,
            ];
        }

        $counts = array_fill_keys(self::TARPIT_STATUSES, 0);
        foreach ($checks as $check) {
            $counts[$check['status']]++;
        }

        return [
            'checks' => $checks,
            'counts' => $counts,
            'findings' => array_values(array_filter($review['findings'] ?? [], is_array(...))),
            'limitation' => 'A clean review covers the supplied files only. It does not prove whole-repository safety, and a skipped check is not a passing check.',
        ];
    }

    /**
     * The Clever measurements before and after the change, one row for each metric of each probe.
     *
     * @return array<string, mixed>
     */
    private function complexity(mixed $before, mixed $after): array
    {
        $side = fn (mixed $measured): array => is_array($measured)
            ? ['status' => is_string($measured['status'] ?? null) ? $measured['status'] : 'unknown', 'reason' => $measured['reason'] ?? null]
            : ['status' => 'unknown', 'reason' => 'No measurement is on record.'];
        $probesOf = fn (mixed $measured): array => array_column(array_filter(is_array($measured['probes'] ?? null) ? $measured['probes'] : [], fn (mixed $probe): bool => is_array($probe) && is_string($probe['key'] ?? null)), null, 'key');
        [$beforeProbes, $afterProbes] = [$probesOf($before), $probesOf($after)];

        $probes = [];
        foreach (array_keys($beforeProbes + $afterProbes) as $key) {
            [$was, $is] = [$beforeProbes[$key] ?? [], $afterProbes[$key] ?? []];
            $rows = [];
            foreach (array_keys(($was['metrics'] ?? []) + ($is['metrics'] ?? [])) as $metric) {
                [$old, $new] = [$was['metrics'][$metric] ?? null, $is['metrics'][$metric] ?? null];
                if (is_scalar($old) || is_scalar($new)) {
                    $rows[] = [
                        'metric' => (string) $metric,
                        'before' => is_scalar($old) ? $old : null,
                        'after' => is_scalar($new) ? $new : null,
                        'unit' => self::unit((string) $metric),
                        'change' => is_numeric($old) && is_numeric($new) && ! is_bool($old) && ! is_bool($new) ? $new - $old : null,
                    ];
                }
            }
            $probes[] = [
                'key' => (string) $key,
                'name' => $is['name'] ?? $was['name'] ?? (string) $key,
                'before' => $was['status'] ?? 'unknown',
                'after' => $is['status'] ?? 'unknown',
                'rows' => $rows,
                'skipped' => array_values(array_filter([$was['skip_reason'] ?? null, $is['skip_reason'] ?? null], is_string(...))),
                'limitations' => array_values(array_unique(array_filter([...($was['caveats'] ?? []), ...($is['caveats'] ?? [])], is_string(...)))),
            ];
        }

        return [
            'before' => $side($before),
            'after' => $side($after),
            'probes' => $probes,
            'limitation' => 'Read each measurement on its own. A lower count does not prove a simpler design, a skipped probe measured nothing, and the measurements are never added into a score.',
        ];
    }

    /**
     * The graph retrieval of a run: what the frozen pack selected and what it left out.
     *
     * @param  array<string, mixed>|null  $frozen  the evidence_pack_frozen entry
     * @param  array{status: string, reason: string|null, pack: array<string, mixed>|null}|null  $read
     * @return array<string, mixed>
     */
    private function retrieval(?array $frozen, ?array $read): array
    {
        $empty = ['framework' => null, 'graphs' => [], 'budget' => null, 'selected' => [], 'selectedCount' => 0, 'missing' => [], 'blockers' => [], 'reusable' => [], 'pack' => null];
        if ($frozen === null) {
            return ['status' => 'missing', 'reason' => 'The journal froze no evidence pack, so the run retrieved from no graph.', ...$empty];
        }

        $reference = ['file' => $frozen['file'] ?? null, 'sha256' => $frozen['pack_sha256'] ?? null, 'schema' => $frozen['schema'] ?? null, 'revision' => $frozen['source_revision'] ?? $frozen['base'] ?? null];
        $pack = $read['pack'] ?? null;
        if ($pack === null) {
            // The journal still says how many items the pack had, so the counts are shown without the contents.
            return [
                'status' => $read['status'] ?? 'missing',
                'reason' => $read['reason'] ?? 'The pack file was not read.',
                ...$empty,
                'selectedCount' => is_int($frozen['items'] ?? null) ? $frozen['items'] : 0,
                'pack' => $reference,
            ];
        }

        $items = array_values(array_filter($pack['items'] ?? [], is_array(...)));
        $omissions = array_values(array_filter($pack['omissions'] ?? [], is_array(...)));
        $framework = is_array($pack['sources']['framework'] ?? null) ? $pack['sources']['framework'] : [];
        $graphs = [];
        foreach (['framework', 'application', 'work'] as $namespace) {
            $source = is_array($pack['sources'][$namespace] ?? null) ? $pack['sources'][$namespace] : [];
            $graphs[] = self::graph($namespace, $namespace, $source['status'] ?? null, $source['manifest_sha256'] ?? null, $items, $omissions);
        }
        foreach (array_filter($pack['sources']['registered'] ?? [], is_array(...)) as $source) {
            $graphs[] = self::graph((string) ($source['name'] ?? 'registered'), 'registered', $source['status'] ?? null, $source['digest'] ?? $source['manifest_sha256'] ?? null, $items, $omissions);
        }

        $item = fn (array $one): array => [
            'id' => $one['id'] ?? null,
            'namespace' => $one['namespace'] ?? null,
            'kind' => $one['kind'] ?? null,
            'mandatory' => ($one['mandatory'] ?? false) === true,
            'reason' => $one['selection_reason'] ?? null,
            'source' => $one['source']['id'] ?? null,
            'revision' => $one['source']['revision'] ?? null,
            'sha256' => $one['source']['sha256'] ?? null,
        ];

        return [
            'status' => 'frozen',
            'reason' => null,
            'framework' => [
                'status' => $framework['status'] ?? 'unknown',
                'packageVersion' => $framework['package_version'] ?? null,
                'docsRevision' => $framework['docs_revision'] ?? null,
                'compatibility' => is_scalar($framework['compatibility'] ?? null) ? $framework['compatibility'] : (is_array($framework['compatibility'] ?? null) ? json_encode($framework['compatibility']) : null),
                'manifest' => $framework['manifest_sha256'] ?? null,
                'documents' => array_map($item, array_values(array_filter($items, fn (array $one): bool => ($one['namespace'] ?? null) === 'framework'))),
                'missing' => array_values(array_filter($omissions, fn (array $one): bool => ($one['namespace'] ?? null) === 'framework')),
            ],
            'graphs' => $graphs,
            'budget' => is_array($pack['budget'] ?? null) ? [
                'maxTokens' => $pack['budget']['max_context_tokens'] ?? null,
                'estimatedTokens' => $pack['budget']['estimated_tokens'] ?? null,
                'estimator' => $pack['budget']['estimator'] ?? null,
                'providerTokens' => $pack['budget']['provider_tokens'] ?? null,
            ] : null,
            'selected' => array_map($item, array_slice($items, 0, self::ITEMS)),
            'selectedCount' => count($items),
            'missing' => array_map(fn (array $one): array => [
                'id' => $one['id'] ?? null,
                'namespace' => $one['namespace'] ?? null,
                'reason' => $one['reason'] ?? null,
                'referent' => $one['referent'] ?? null,
                'estimatedTokens' => $one['estimated_tokens'] ?? null,
            ], $omissions),
            'blockers' => array_values(array_filter($pack['blockers'] ?? [], is_array(...))),
            'reusable' => array_map($item, array_values(array_filter($items, fn (array $one): bool => preg_match('/reus|seam|scaffold/i', (string) ($one['kind'] ?? '')) === 1))),
            'pack' => [...$reference, 'mode' => $pack['mode'] ?? null],
        ];
    }

    /**
     * @param  list<array<string, mixed>>  $items
     * @param  list<array<string, mixed>>  $omissions
     * @return array<string, mixed>
     */
    private static function graph(string $name, string $namespace, mixed $status, mixed $digest, array $items, array $omissions): array
    {
        $in = fn (array $one): bool => ($one['namespace'] ?? null) === $namespace;

        return [
            'name' => $name,
            'namespace' => $namespace,
            'status' => is_string($status) ? $status : 'unknown',
            'digest' => is_string($digest) ? $digest : null,
            'selected' => count(array_filter($items, $in)),
            'missing' => count(array_filter($omissions, $in)),
        ];
    }

    /** The unit a metric names in its own name, or null when it names none. */
    private static function unit(string $metric): ?string
    {
        foreach (self::UNITS as $suffix => $unit) {
            if (str_ends_with($metric, $suffix) || $metric === ltrim($suffix, '_')) {
                return $unit;
            }
        }

        return null;
    }

    private static function command(mixed $command): ?string
    {
        return match (true) {
            is_string($command) && $command !== '' => $command,
            is_array($command) && $command !== [] => implode(' ', array_filter($command, is_string(...))),
            default => null,
        };
    }
}
