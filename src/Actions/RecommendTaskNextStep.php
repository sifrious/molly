<?php

namespace Sifrious\Molly\Actions;

use RuntimeException;
use Sifrious\Molly\Contracts\AttemptRefusal;
use Sifrious\Molly\Inference\InferenceTrace;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Verification\AttemptEvidence;
use Throwable;

class RecommendTaskNextStep
{
    public function __construct(private EvaluateWithTypeSafe $evaluator, private ReadTaskAttempts $attempts) {}

    /** @return array<string, mixed> */
    public function handle(string $reference): array
    {
        $task = app(ShowTask::class)->handle($reference);
        $run = $task->runs->last();
        $advice = $this->deterministic($task, $run);
        $evidence = $run === null ? null : $this->evidence($task, $run);
        $eligible = $task->status === 'failed' && $run?->status === 'failed' && $advice['retry_allowed'];
        if ($eligible && ! $this->hasEvidence($evidence)) {
            $advice['reason'] .= ' No usable verification or Tarpit evidence was saved, so Molly did not request a model recommendation.';
            $advice['provider']['reason'] = 'missing_evidence';
        } elseif ($eligible) {
            $started = hrtime(true);
            try {
                $evaluation = InferenceTrace::within(storage_path('molly/'.$run->id.'/advice-inference'), 'task_advice', fn (): array => $this->evaluator->handle($evidence), $inference);
            } catch (Throwable) {
                $evaluation = ['status' => 'unavailable', 'reason' => 'provider_unavailable'];
            }
            $evaluation['duration_ms'] = (int) round((hrtime(true) - $started) / 1_000_000);
            $current = Task::find($task->id)?->load('runs')
                ?? throw new RuntimeException('TASK_NOT_FOUND: The task was removed while Molly requested advice.');
            $latest = $current->runs->last();
            $advice = $this->deterministic($current, $latest);
            if ($current->status !== $task->status || $current->runs->count() !== $task->runs->count() || $latest?->id !== $run->id || $this->reportWithoutAdvice($latest) !== $this->reportWithoutAdvice($run)) {
                $advice['status'] = 'fallback';
                $advice['fallback'] = true;
                $advice['reason'] .= ' Saved evidence changed during the request, so Molly discarded the Jev recommendation.';
                $advice['provider'] = $this->provider($evaluation);
                $advice['provider']['reason'] = 'evidence_changed';
            } elseif ($advice['retry_allowed']) {
                $advice = $this->applyEvaluation($advice, $evaluation, $current);
            }
            $advice['inference'] = $inference ?? null;
            $run = $latest;
        }
        if ($run?->hasEnded()) {
            $advice['persisted'] = $this->save($run, $advice);
            if (! $advice['persisted']) {
                $current = Task::find($task->id)?->load('runs')
                    ?? throw new RuntimeException('TASK_NOT_FOUND: The task was removed before Molly saved advice.');
                $advice = $this->deterministic($current, $current->runs->last());
                $advice['status'] = 'fallback';
                $advice['fallback'] = true;
                $advice['provider']['reason'] = 'evidence_changed';
                $advice['reason'] .= ' Saved evidence changed before advice could be stored. Request advice again to review the current evidence.';
            }
        }

        return $advice;
    }

    /** @return array<string, mixed> */
    private function deterministic(Task $task, ?Run $run): array
    {
        ['used' => $count, 'limit' => $limit, 'repeated' => $repeated, 'refusal' => $refusal] = $this->attempts->handle($task);
        $retryAllowed = $refusal === null && in_array($task->status, ['failed', 'stopped'], true);
        [$action, $reason] = match (true) {
            $refusal === AttemptRefusal::LimitInvalid => ['inspect', 'The attempt limit is invalid. '.$refusal->correction().' before starting another attempt.'],
            $task->status === 'running' => ['wait', 'This task is marked running. Inspect its current evidence before requesting another action.'],
            $task->status === 'completed' => ['done', 'This task is completed. Review the saved evidence and changed files before committing.'],
            $refusal === AttemptRefusal::LimitReached => ['stop', 'This task has used all '.$limit.' allowed attempts. Another start or retry is blocked.'],
            $refusal === AttemptRefusal::BudgetInvalid => ['inspect', 'The repair budget is invalid. '.$refusal->correction().' before starting another attempt.'],
            $refusal === AttemptRefusal::BudgetExhausted => ['stop', 'The same failure has happened '.$repeated['failures'].' times, which uses up the repair budget. Another start or retry is blocked.'],
            $task->status === 'pending' => ['start', 'This task is pending and has an attempt available. Start it when you are ready.'],
            $task->status === 'stopped' => ['inspect', 'This task stopped. Inspect any applied changes before choosing whether to retry.'],
            $task->status === 'failed' => ['inspect', $run === null ? 'This task failed without a saved attempt. Inspect the task before choosing whether to retry.' : 'This task failed. Inspect its test and Tarpit evidence before choosing whether to retry.'],
            default => ['inspect', 'This task has an unrecognized status. Inspect the saved record before continuing.'],
        };

        return [
            'task_id' => $task->id, 'run_id' => $run?->id, 'task_reference' => $task->reference(),
            'status' => 'deterministic', 'next_action' => $action, 'reason' => $reason,
            'retry_allowed' => $retryAllowed, 'command' => $this->command($action, $task, $run),
            'observed' => ['task_status' => $task->status, 'attempt_count' => $count, 'max_attempts' => $refusal === AttemptRefusal::LimitInvalid ? null : $limit],
            'evidence_refs' => ['task' => 'molly:task '.$task->id, 'run' => $run === null ? null : 'molly:show '.$run->id, 'verification' => $run === null ? null : 'report.verification', 'review' => $run === null ? null : 'report.review'],
            'provider' => $this->provider(['status' => 'not_requested', 'reason' => 'deterministic_guidance']),
            'confidence' => null, 'fallback' => false, 'persisted' => false, 'recorded_at' => now()->toIso8601String(),
        ];
    }

    /**
     * @param  array<string, mixed>  $advice
     * @param  array<string, mixed>  $evaluation
     * @return array<string, mixed>
     */
    private function applyEvaluation(array $advice, array $evaluation, Task $task): array
    {
        $advice['provider'] = $this->provider($evaluation);
        $advice['confidence'] = $this->probability($evaluation['confidence'] ?? null);
        $choice = $evaluation['next_action'] ?? null;
        if (($evaluation['status'] ?? null) !== 'evaluated' || ! in_array($choice, ['continue', 'retry', 'stop', 'needs_review'], true)) {
            $advice['status'] = 'fallback';
            $advice['fallback'] = true;
            $advice['reason'] .= ' '.$this->fallbackReason($evaluation['reason'] ?? null);

            return $advice;
        }

        $advice['status'] = 'evaluated';
        $advice['next_action'] = match ($choice) {
            'retry' => 'retry',
            'stop' => 'stop',
            default => 'inspect',
        };
        $advice['reason'] = match ($choice) {
            'retry' => 'Jev recommends another bounded attempt. Retry is allowed, but the recorded failure remains until a new attempt passes its required checks.',
            'stop' => 'Jev recommends ending this approach. Another retry is still allowed by the attempt limit, but this advice recommends against it. No task state changed.',
            'continue' => 'Jev returned continue, but this task failed. Inspect the recorded checks before choosing whether to retry. The recommendation does not establish success.',
            default => 'Jev recommends human review. Inspect the recorded evidence before choosing whether to retry.',
        };
        $advice['command'] = $this->command($advice['next_action'], $task, $task->runs->last());

        return $advice;
    }

    private function command(string $action, Task $task, ?Run $run): ?string
    {
        return match ($action) {
            'start' => 'php artisan molly:start '.$task->reference(),
            'retry' => 'php artisan molly:retry '.$task->reference(),
            'stop' => null,
            default => $run === null ? 'php artisan molly:task '.$task->reference() : 'php artisan molly:show '.$run->id,
        };
    }

    private function fallbackReason(mixed $reason): string
    {
        return match ($reason) {
            'disabled', 'jev_disabled' => 'Jev is disabled, so this is deterministic guidance.',
            'provider_not_allowed' => 'MOLLY_PROVIDERS does not allow typesafe, so Molly sent Jev no request. This is deterministic guidance.',
            'providers_invalid' => 'MOLLY_PROVIDERS is not a valid list, so Molly sent Jev no request. This is deterministic guidance.',
            'capability_missing' => 'Jev is enabled, but the installed Laravel AI does not provide classification, so this is deterministic guidance.',
            'invalid_config' => 'Jev is not configured for a request. No model recommendation is available.',
            'invalid_evidence' => 'The saved evidence could not be sent to Jev. Molly kept the deterministic guidance.',
            'provider_error' => 'The Jev provider request failed. Molly kept the deterministic guidance.',
            'low_confidence' => 'Jev confidence was below the configured threshold. Molly kept the deterministic guidance.',
            default => 'Jev did not return a usable recommendation. Molly kept the deterministic guidance.',
        };
    }

    /**
     * @param  array<string, mixed>  $evaluation
     * @return array<string, mixed>
     */
    private function provider(array $evaluation): array
    {
        $answers = [];
        $answer = $evaluation['answers']['next_action'] ?? [];
        if (in_array($answer['choice'] ?? null, ['continue', 'retry', 'stop', 'needs_review'], true)) {
            $probabilities = [];
            foreach (['continue', 'retry', 'stop', 'needs_review'] as $choice) {
                $probabilities[$choice] = $this->probability($answer['probabilities'][$choice] ?? null);
            }
            $answers['next_action'] = ['type' => 'choice', 'choice' => $answer['choice'], 'confidence' => $this->probability($answer['confidence'] ?? null), 'probabilities' => $probabilities];
        }

        return [
            'name' => 'typesafe', 'status' => AttemptEvidence::text($evaluation['status'] ?? 'unavailable', 32),
            'reason' => AttemptEvidence::text($evaluation['reason'] ?? 'provider_unavailable', 64),
            'model' => isset($evaluation['model']) ? AttemptEvidence::text($evaluation['model'], 128) : null,
            'threshold' => $this->probability(config('molly.jev.confidence_threshold')),
            'answers' => $answers, 'duration_ms' => is_int($evaluation['duration_ms'] ?? null) ? $evaluation['duration_ms'] : null,
        ];
    }

    /** @param array<string, mixed>|null $evidence */
    private function hasEvidence(?array $evidence): bool
    {
        return in_array($evidence['verification']['status'] ?? null, ['passed', 'failed', 'error', 'timeout'], true)
            || ! empty($evidence['review']['checks']) || ! empty($evidence['review']['findings']);
    }

    /** @return array<string, mixed> */
    private function evidence(Task $task, Run $run): array
    {
        $report = $run->report ?? [];
        $evidence = ['prompt' => AttemptEvidence::text($task->redactedPrompt(), 2048), 'verification' => [], 'review' => ['checks' => [], 'findings' => []]];
        if (is_string($report['verification']['status'] ?? null)) {
            $evidence['verification']['status'] = AttemptEvidence::text($report['verification']['status'], AttemptEvidence::STATUS);
        }
        $evidence['verification'] += AttemptEvidence::counts($report['verification'] ?? []);
        foreach (range('A', 'G') as $code) {
            if (is_string($report['review']['checks'][$code]['status'] ?? null)) {
                $evidence['review']['checks'][$code] = ['status' => AttemptEvidence::text($report['review']['checks'][$code]['status'], AttemptEvidence::STATUS)];
            }
        }
        $evidence['review']['findings'] = AttemptEvidence::findings($report['review']['findings'] ?? [], $task->paths ?? []);

        return $evidence;
    }

    private function probability(mixed $value): ?float
    {
        return (is_int($value) || is_float($value)) && is_finite((float) $value) && $value >= 0 && $value <= 1 ? (float) $value : null;
    }

    /** @return array<string, mixed> */
    private function reportWithoutAdvice(?Run $run): array
    {
        $report = $run?->report ?? [];
        unset($report['advice']);

        return $report;
    }

    /** @param array<string, mixed> $advice */
    private function save(Run $run, array $advice): bool
    {
        return $run->getConnection()->transaction(function () use ($run, $advice): bool {
            $task = Task::whereKey($advice['task_id'])->lockForUpdate()->firstOrFail();
            $saved = Run::whereKey($run->id)->lockForUpdate()->firstOrFail();
            // A new seam check can change the latest evidence without changing the code-attempt count.
            $latestId = $task->runs()->reorder()->latest()->orderByDesc('id')->value('id');
            if ($task->status !== $advice['observed']['task_status'] || $task->attemptsUsed() !== $advice['observed']['attempt_count']
                || $latestId !== $run->id || $task->reference() !== $advice['task_reference'] || $saved->status !== $run->status || $this->reportWithoutAdvice($saved) !== $this->reportWithoutAdvice($run)) {
                return false;
            }
            $saved->timestamps = false;
            $saved->update(['report' => [...($saved->report ?? []), 'advice' => [...$advice, 'persisted' => true]]]);

            return true;
        });
    }
}
