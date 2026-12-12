<?php

namespace Sifrious\Molly\Seams;

/**
 * Where a seam plan stands, worked out from its attempts and from what people did. Nothing of it is saved.
 */
final readonly class SeamProgress
{
    /** @param  array<string, array<string, mixed>>  $results  the latest result of each step, in the order the steps first ran */
    private function __construct(public string $status, public int $cursor, public array $results, public ?string $activeRunId) {}

    /**
     * @param  list<array{id: string}>  $steps  the steps of the plan, in order
     * @param  list<array{id: string, status: string, report: array<string, mixed>}>  $attempts  oldest first
     * @param  bool  $written  the tests were written, so the plan has a task
     * @param  ?array<string, string>  $acknowledgement  what the receiving agent acknowledged
     */
    public static function of(array $steps, array $attempts, bool $written, bool $cancelRequested, bool $superseded, ?array $acknowledgement): self
    {
        $results = [];
        $activeRunId = null;
        $lastState = 'PASS';
        foreach ($attempts as $attempt) {
            if (in_array($attempt['status'], ['queued', 'running'], true)) {
                $activeRunId = $attempt['id'];

                continue;
            }
            $result = $attempt['report']['step_result'] ?? null;
            if ($result === null) {
                // The task ended this attempt before its step had a result.
                continue;
            }
            $step = $attempt['report']['seam']['step_id'];
            if ($step === 'handoff' && isset($result['observed']['acknowledgement'])) {
                // The acknowledgement was there before this attempt read it, so it is listed first.
                $results += ['handoff_acknowledgement' => $acknowledgement];
            }
            $results[$step] = [...$result, 'attempt_id' => $attempt['id'], 'artifacts' => $attempt['report']['seam']['artifacts']];
            $lastState = $result['state'];
        }
        if ($acknowledgement !== null) {
            $results += ['handoff_acknowledgement' => $acknowledgement];
        }
        $cursor = collect($steps)->takeWhile(fn (array $step): bool => ($results[$step['id']]['state'] ?? null) === 'PASS')->count();
        $status = match (true) {
            $cancelRequested && $activeRunId === null => 'cancelled',
            $cancelRequested => 'cancelling',
            $superseded => 'superseded',
            ! $written => 'preview',
            $steps !== [] && $cursor === count($steps) => 'completed',
            $lastState !== 'PASS' => 'blocked',
            default => 'ready',
        };

        return new self($status, $cursor, $results, $activeRunId);
    }
}
