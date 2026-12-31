<?php

namespace Sifrious\Molly\Execution;

use Sifrious\Molly\CodedMessage;
use Sifrious\Molly\Settings\RunSettings;

/**
 * What a run writes about itself in its report and its events. It is worked out from values that the run already
 * has, and reads no configuration, file, clock or database.
 */
final class RunRecord
{
    /**
     * The report that a run is saved with before it starts.
     *
     * @param  list<string>  $paths
     * @param  mixed  $redBaseline  the RED run of the locked test
     * @param  array<string, mixed>|null  $taskCreation  the snapshot that was taken when the task was created
     * @param  array<string, mixed>  $before  the snapshot of the files before the run changes them
     * @return array<string, mixed>
     */
    public static function initialReport(array $paths, string $testPath, ?string $testDigest, bool $allowTestEdits, mixed $redBaseline, ?array $taskCreation, array $before, RunSettings $settings): array
    {
        return [
            'scope' => $paths,
            'protected_test' => [
                'path' => $testPath,
                'digest' => $testDigest,
                'writable' => $allowTestEdits,
            ],
            'red_baseline' => $redBaseline,
            'provider' => $settings->agent,
            'model' => $settings->model,
            'snapshots' => [
                'task_creation' => $taskCreation,
                'before' => $before,
                'after' => ['status' => 'not_captured', 'reason' => 'The run has not captured the final workspace.'],
            ],
            'components' => ['status' => 'not_compared', 'reason' => 'The run has not captured the final workspace.'],
        ];
    }

    /**
     * Where the run was dispatched, for the dispatch_requested lifecycle event.
     *
     * @param  array<string, mixed>|null  $target  the execution target of the run, when it has one
     * @return array<string, mixed>
     */
    public static function dispatchPayload(?array $target): array
    {
        if (($target['kind'] ?? null) !== 'orb') {
            return ['target' => 'local'];
        }

        return [
            'target' => 'orb',
            'orb_id' => $target['target_id'] ?? null,
            'orb_name' => $target['orb']['name'] ?? null,
            'device' => $target['orb']['device'] ?? null,
            'runtime' => $target['orb']['runtime'] ?? null,
            'model' => $target['orb']['model'] ?? null,
            'capabilities' => $target['capabilities'] ?? [],
            'repository' => $target['repository']['path'] ?? null,
            'worktree' => $target['worktree'] ?? null,
            'starting_revision' => $target['starting_revision'] ?? null,
            'prompt_sha256' => $target['prompt_sha256'] ?? null,
            'selection_reason' => $target['selection_reason'] ?? null,
        ];
    }

    /**
     * The Orb an attempt ran on and how it ended, for the lifecycle event that ends it. Empty for a run without an Orb.
     *
     * @param  array<string, mixed>  $report  the report the run ended with
     * @return array<string, mixed>
     */
    public static function endingPayload(array $report): array
    {
        $target = $report['execution_target'] ?? null;
        if (! is_array($target) || ($target['kind'] ?? null) !== 'orb') {
            return [];
        }

        return ['execution_target' => [
            'kind' => 'orb',
            'orb_id' => $target['target_id'] ?? null,
            'orb_name' => $target['orb']['name'] ?? null,
            'worktree' => $target['worktree'] ?? null,
            'result' => $target['result'] ?? null,
            'diff_sha256' => $target['diff']['sha256'] ?? null,
        ]];
    }

    /**
     * The verifier record, and the task/run ids for the diff and receipt, of a run that is about to end.
     * A stop before Pest still records verification as not_run. A stop before a patch records the diff as
     * not_produced. The ids are the trace, not a claim that a model ran.
     *
     * When the end of a run cannot be saved, the run is ended a second time with the same report. It then
     * keeps the diff and the receipt of the first time.
     *
     * @param  array<string, mixed>  $report
     * @return array<string, mixed> the keys to set in the report
     */
    public static function trace(array $report, string $runId, ?string $taskId): array
    {
        $trace = [];

        if (! is_array($report['verification'] ?? null)) {
            $trace['verification'] = [
                'status' => 'not_run',
                'reason' => self::failureCode(is_string($report['error'] ?? null) ? $report['error'] : null),
            ];
        }

        if (! is_array($report['diff'] ?? null) || $report['diff'] === []) {
            $captured = $report['execution_target']['diff'] ?? null;
            $changes = $report['changes'] ?? null;
            $status = 'not_produced';
            if (is_array($captured) && ($captured['status'] ?? null) === 'captured') {
                $status = 'captured';
            } elseif (is_array($changes) && $changes !== []) {
                $status = 'edits_recorded';
            }
            $trace['diff'] = [
                'id' => is_array($captured) && is_string($captured['sha256'] ?? null) ? $captured['sha256'] : $runId,
                'task_id' => $taskId,
                'run_id' => $runId,
                'status' => $status,
            ];
            if ($status === 'not_produced') {
                $trace['diff']['reason'] = self::failureCode(is_string($report['error'] ?? null) ? $report['error'] : null);
            }
        }

        if (! is_array($report['receipt'] ?? null) || $report['receipt'] === []) {
            $pest = null;
            foreach ($report['verification_receipts'] ?? [] as $receipt) {
                if (is_array($receipt) && ($receipt['verifier'] ?? null) === 'pest') {
                    $pest = $receipt;
                    break;
                }
            }
            $state = is_array($pest) ? ($pest['state'] ?? null) : ($report['verification_outcomes']['pest']['state'] ?? null);
            $trace['receipt'] = [
                'id' => is_array($pest) && is_string($pest['evidence_digest'] ?? null) ? $pest['evidence_digest'] : $runId,
                'task_id' => $taskId,
                'run_id' => $runId,
                'verifier' => 'pest',
                'state' => is_string($state) ? $state : 'not_run',
            ];
        }

        return $trace;
    }

    private static function failureCode(?string $message): string
    {
        return CodedMessage::split($message ?? '')[0] ?? 'VERIFICATION_NOT_RUN';
    }
}
