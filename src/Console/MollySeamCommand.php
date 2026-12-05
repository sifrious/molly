<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use Sifrious\Molly\Actions\SeamWorkflow;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamGraph;

use function Laravel\Prompts\info;
use function Laravel\Prompts\note;
use function Laravel\Prompts\table;
use function Laravel\Prompts\warning;

class MollySeamCommand extends Command
{
    use ReportsFailures;

    protected $signature = 'molly:seam {operation : list, inspect, compare, validate, plan, preview, write, advance, status, report, cancel, acknowledge, resume, or graph}
        {--workspace= : Consuming application directory}
        {--seam= : Package/seam ID from list}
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
            foreach (['workspace', 'seam', 'plan', 'revision', 'digest', 'step', 'key', 'actor', 'recipient', 'candidate-digest', 'evidence-digest'] as $name) {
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
            } else {
                note(json_encode($result, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR));
            }

            return isset($result['run_status']) && in_array($result['run_status'], ['failed', 'stopped'], true) ? self::FAILURE : self::SUCCESS;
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
}
