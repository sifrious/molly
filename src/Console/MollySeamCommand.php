<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use Sifrious\Molly\Actions\SeamWorkflow;
use Sifrious\Molly\Seams\SeamCoverage;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamGraph;

use function Laravel\Prompts\info;
use function Laravel\Prompts\note;
use function Laravel\Prompts\table;
use function Laravel\Prompts\warning;

class MollySeamCommand extends Command
{
    use ReportsFailures;

    protected $signature = 'molly:seam {operation : list, inspect, compare, validate, plan, preview, write, advance, status, report, cancel, acknowledge, resume, graph, or coverage}
        {--workspace= : Consuming application directory}
        {--seam= : Package/seam ID from list, or a catalogue ID to show its coverage cells}
        {--family= : Behavior family ID to show its coverage cells}
        {--contract= : JSON input contract file}
        {--plan= : Completed Molly planning review ID}
        {--revision= : Saved seam revision ID (optional for graph)}
        {--digest= : Reviewed revision SHA-256}
        {--step= : Next permitted step ID}
        {--key= : Idempotency key for this transition}
        {--actor= : author, implementer, verifier, or coordinator}
        {--candidate-digest= : Handoff candidate SHA-256}
        {--evidence-digest= : Handoff evidence SHA-256}
        {--recipient= : Receiving agent identifier}
        {--wait : Execute the bounded step locally instead of queuing it}
        {--json : Print structured output}';

    protected $description = 'Inspect editable seam instructions and execute verified plan steps';

    public function handle(SeamWorkflow $workflow): int
    {
        try {
            $input = ['operation' => $this->argument('operation')];
            foreach (['workspace', 'seam', 'family', 'plan', 'revision', 'digest', 'step', 'key', 'actor', 'recipient', 'candidate-digest', 'evidence-digest'] as $name) {
                if ($this->option($name) !== null) {
                    $input[str_replace('-', '_', $name)] = $this->option($name);
                }
            }
            $input['workspace'] ??= base_path();
            if ($this->option('contract') !== null) {
                $path = $this->option('contract');
                if (! is_file($path) || ! is_readable($path) || filesize($path) > 262144) {
                    throw new SeamError('INPUT_INVALID', 'Choose a readable JSON contract no larger than 256 KiB.', $path);
                }
                $input['contract'] = json_decode(file_get_contents($path), true, 64, JSON_THROW_ON_ERROR);
            }
            $result = $workflow->handle($input, (bool) $this->option('wait'));
            if ($this->option('json')) {
                $this->writeJson($result);
            } elseif ($input['operation'] === 'graph') {
                $this->graphSummary($result);
            } elseif ($input['operation'] === 'coverage') {
                $this->coverageSummary($result);
            } else {
                note(json_encode($result, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR));
            }

            $failed = (isset($result['run_status']) && in_array($result['run_status'], ['failed', 'stopped'], true))
                || ($input['operation'] === 'coverage' && $result['status'] !== 'pass');

            return $failed ? self::FAILURE : self::SUCCESS;
        } catch (\Throwable $exception) {
            return $this->reportFailure($exception->getMessage(), ['error' => SeamError::from($exception)->toArray()]);
        }
    }

    private function graphSummary(array $graph): void
    {
        $catalogue = $graph['coverage']['catalogue'];
        info("{$catalogue['entries']} catalogue seams: {$catalogue['executable']} executable, {$catalogue['without_executable_pack']} without an executable pack.");
        foreach ($catalogue['disagreements'] as $row) {
            warning("{$row['source_guide_id']} is declared {$row['declared']} but its pack is {$row['derived']}.");
        }
        if ($graph['freshness'] !== null) {
            $freshness = $graph['freshness'];
            $message = "Revision evidence is {$freshness['status']}".($freshness['reason'] === null ? '.' : " ({$freshness['reason']}).");
            $freshness['status'] === 'current' ? info($message) : warning($message);
            $steps = array_values(array_filter($graph['nodes'], fn (array $node): bool => $node['type'] === 'plan_step'));
            usort($steps, fn (array $left, array $right): int => $left['metadata']['position'] <=> $right['metadata']['position']);
            table(['Step', 'State', 'Current'], array_map(fn (array $node): array => [$node['label'], $node['metadata']['state'],
                match ($node['metadata']['current']) {
                    true => 'yes', false => 'no', null => 'not recorded'
                }], $steps));
        }
        note('Unsupported relations: '.implode(', ', SeamGraph::UNSUPPORTED_RELATIONS).'. Add --json for the full graph.');
    }

    private function coverageSummary(array $coverage): void
    {
        $counts = $coverage['counts'];
        info("{$counts['cells']} cells from {$counts['rows']} catalogue rows ({$counts['core']} core Laravel, {$counts['ecosystem']} ecosystem) and {$counts['languages']} languages.");
        table(['Language', ...SeamCoverage::DISPOSITIONS], array_map(fn (string $language): array => [$language,
            ...array_values($counts['by_language'][$language]['disposition'])], array_keys(SeamCoverage::LANGUAGES)));
        $failed = array_filter($coverage['checks'], fn (array $check): bool => $check['status'] !== 'pass');
        if ($failed === []) {
            info('All '.count($coverage['checks']).' coverage checks pass against catalogue '.substr($coverage['catalogue']['sha256'], 0, 12).'.');
        }
        foreach ($failed as $name => $check) {
            warning("{$name}: ".implode('; ', array_map(fn (array $finding): string => "{$finding['id']} {$finding['reason']}", array_slice($check['findings'], 0, 5)))
                .(count($check['findings']) > 5 ? ' and '.(count($check['findings']) - 5).' more.' : '.'));
        }
        table(['Queue', ...SeamCoverage::ACTIONS, 'Tracking issues'], array_map(fn (array $queue): array => [$queue['id'],
            ...array_values($queue['actions']), count($queue['issues'])], $coverage['queues']));
        if (isset($coverage['filter']) && $coverage['seams'] === []) {
            warning('No catalogue row matches both --seam='.$coverage['filter']['seam'].' and --family='.$coverage['filter']['family'].'.');
        } elseif (isset($coverage['cells'])) {
            table(['Cell', 'Disposition', 'Mapping', 'Next', 'Tracked by'], array_map(fn (array $cell): array => [$cell['id'], $cell['disposition'],
                $cell['mapping'], $cell['next_action'] ?? 'closed', $cell['tracked_by'] ?? ''], $coverage['cells']));
        }
        note('Add --json for queue cell IDs. Add --seam=ID or --family=ID for cells, variants and provenance.');
    }
}
