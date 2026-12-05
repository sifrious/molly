<?php

namespace Sifrious\Molly\Inference;

use Closure;
use Illuminate\Http\Client\Events\ConnectionFailed;
use Illuminate\Http\Client\Events\RequestSending;
use Illuminate\Http\Client\Events\ResponseReceived;
use Sifrious\Molly\Agents\AcceptanceWriter;
use Sifrious\Molly\Agents\ReadinessCheck;
use Sifrious\Molly\Agents\TarpitReviewer;
use Throwable;
use WeakMap;

/**
 * Private, additive evidence for synchronous Molly stages. The active scope is
 * restored in finally (including in queue workers). Parallel review has its own
 * process and writes an independent record in the run's evidence directory.
 * Nothing in this class grants a verifier pass or admits an inference request.
 */
final class InferenceTrace
{
    private static ?self $active = null;

    private static ?InferenceAttempt $attempt = null;

    private static ?WeakMap $listeners = null;

    private array $calls = [];

    private array $record;

    private int $started;

    private string $path;

    private function __construct(private string $directory, string $stage, array $correlation)
    {
        $this->started = hrtime(true);
        $id = bin2hex(random_bytes(16));
        $this->path = $directory.'/'.$id.'.json';
        $this->record = [
            'schema_version' => 1,
            'id' => $id,
            'stage' => $stage,
            'status' => 'started',
            'started_at' => gmdate('c'),
            'finished_at' => null,
            'latency_ms' => null,
            'not_requested_reason' => null,
            'branch_id' => self::identifier($correlation['branch_id'] ?? null),
            'attempt_id' => self::identifier($correlation['attempt_id'] ?? null),
            'failure_code' => null,
            'evidence_ref' => $this->path,
            'measurement_origin' => 'unverified',
        ];
    }

    public static function agentStage(object $agent): string
    {
        return match (true) {
            $agent instanceof AcceptanceWriter => 'story',
            $agent instanceof TarpitReviewer => 'review',
            $agent instanceof ReadinessCheck => 'readiness_probe',
            default => 'generation',
        };
    }

    /** Capture domain validation failures as well as transport outcomes. */
    public static function within(string $directory, string $stage, Closure $work, ?array &$evidence = null, array $correlation = []): mixed
    {
        $previous = self::$active;
        $trace = self::$active = new self($directory, $stage, $correlation);
        try {
            $trace->write();
            $result = $work();
            $trace->record['status'] = 'returned';

            return $result;
        } catch (Throwable $exception) {
            $trace->record['status'] = 'failed';
            $trace->record['failure_code'] = InferenceAttempt::failure($exception);

            throw $exception;
        } finally {
            self::$active = $previous;
            $trace->record['finished_at'] = gmdate('c');
            $trace->record['latency_ms'] = intdiv(hrtime(true) - $trace->started, 1_000_000);
            $saved = $trace->write();
            $evidence = [...$trace->document(), 'persistence_status' => $saved ? 'saved' : 'unavailable'];
        }
    }

    public static function observe(string $stage, string $provider, ?string $model, Closure $work): mixed
    {
        if (self::$active === null) {
            return self::within(storage_path('molly/inference'), $stage, fn () => self::observe($stage, $provider, $model, $work));
        }
        $trace = self::$active;
        if ($stage === 'generation' && in_array($trace->record['stage'], ['generation', 'repair', 'test_authoring'], true)) {
            $stage = $trace->record['stage'];
        }
        $attempt = new InferenceAttempt($stage, $provider, $model, fn () => $trace->write());
        $trace->calls[] = $attempt;
        $previous = self::$attempt;
        self::$attempt = $attempt;
        try {
            self::listen();
            $trace->write();
            $result = $work($attempt);
            if ($attempt->toArray()['status'] === 'started') {
                $attempt->finish();
            }

            return $result;
        } catch (Throwable $exception) {
            $attempt->finish(InferenceAttempt::failure($exception));

            throw $exception;
        } finally {
            self::$attempt = $previous;
        }
    }

    /** A known deterministic policy did not invoke a transport. Not a guessed zero. */
    public static function notRequested(string $reason): void
    {
        if (self::$active !== null && self::$active->calls === []) {
            self::$active->record['not_requested_reason'] = $reason;
            self::$active->write();
        }
    }

    /** Reuse the admission probe; do not issue extra provider requests for telemetry. */
    public static function modelFacts(string $model, mixed $loaded, mixed $installed, mixed $available): void
    {
        if (self::$attempt?->toArray()['provider'] === 'ollama') {
            self::$attempt->modelFacts($model, $loaded, $installed, $available);
        }
    }

    private static function identifier(mixed $value): ?string
    {
        return is_string($value) && preg_match('/\\A[a-zA-Z0-9_-]{1,128}\\z/', $value) === 1 ? $value : null;
    }

    /** One listener per dispatcher, active only for the synchronous transport call. */
    private static function listen(): void
    {
        try {
            $events = app('events');
            self::$listeners ??= new WeakMap;
            if (isset(self::$listeners[$events])) {
                return;
            }
            foreach ([RequestSending::class, ResponseReceived::class, ConnectionFailed::class] as $type) {
                $events->listen($type, static function (object $event): void {
                    try {
                        self::$attempt?->event($event);
                    } catch (Throwable) {
                        // Telemetry must not change provider error or completion semantics.
                    }
                });
            }
            self::$listeners[$events] = true;
        } catch (Throwable) {
            // A custom dispatcher may not expose HTTP events. SDK/unknown evidence remains.
        }
    }

    private function document(): array
    {
        return [...$this->record, 'calls' => array_map(fn (InferenceAttempt $call): array => $call->toArray(), $this->calls)];
    }

    /** Atomic, private snapshots survive a stopped child; a started request is not a zero. */
    private function write(): bool
    {
        $temporary = $this->path.'.tmp';
        $mask = umask(0077);
        try {
            if (is_link($this->directory) || (! is_dir($this->directory) && ! @mkdir($this->directory, 0700, true) && ! is_dir($this->directory))) {
                return false;
            }
            if (! @chmod($this->directory, 0700)) {
                return false;
            }
            if (is_link($temporary) || @file_put_contents($temporary, json_encode($this->document(), JSON_THROW_ON_ERROR), LOCK_EX) === false) {
                return false;
            }

            return @chmod($temporary, 0600) && @rename($temporary, $this->path);
        } catch (Throwable) {
            return false;
        } finally {
            umask($mask);
            @unlink($temporary);
        }
    }

    /**
     * Report observed provider counters only. Known subtotals are not totals when
     * a call, response, stage or field was not observed; SDK and Amp values are separate.
     */
    public static function report(string $directory, array $expected = []): array
    {
        $stages = [];
        $errors = [];
        foreach (glob($directory.'/*.json') ?: [] as $path) {
            try {
                if (is_link($path) || ! is_file($path)) {
                    throw new \RuntimeException('Invalid inference record path.');
                }
                $record = json_decode((string) @file_get_contents($path), true, flags: JSON_THROW_ON_ERROR);
                if (! is_array($record) || ($record['schema_version'] ?? null) !== 1 || basename($path) !== ($record['id'] ?? '').'.json' || ! self::validStage($record)) {
                    throw new \RuntimeException('Invalid inference record.');
                }
                $stages[] = $record;
            } catch (Throwable) {
                $errors[] = basename($path);
            }
        }
        $missing = array_values(array_diff($expected, array_column($stages, 'stage')));
        $totals = self::subtotals($stages);
        $status = $stages === [] ? 'unavailable' : ($errors !== [] || $missing !== [] || $totals['unknown_calls'] > 0 || $totals['unmeasured_stages'] > 0 ? 'partial' : 'observed');

        return [
            'schema_version' => 1,
            'status' => $status,
            'measurement_origin' => 'unverified',
            'missing_stages' => $missing,
            'unreadable_records' => $errors,
            'stages' => $stages,
            ...$totals,
        ];
    }

    private static function validStage(array $record): bool
    {
        if (! is_string($record['stage'] ?? null) || ! in_array($record['status'] ?? null, ['started', 'returned', 'failed'], true) || ! is_array($record['calls'] ?? null) || ! array_is_list($record['calls'])) {
            return false;
        }
        foreach ($record['calls'] as $call) {
            if (! is_array($call) || ! is_array($call['requests'] ?? null) || ! array_is_list($call['requests'])) {
                return false;
            }
            foreach ($call['requests'] as $request) {
                if (! is_array($request)) {
                    return false;
                }
            }
        }

        return true;
    }

    private static function subtotals(array $stages): array
    {
        $input = $output = null;
        $unknown = $unmeasured = $notRequested = 0;
        foreach ($stages as $stage) {
            if ($stage['calls'] === [] && is_string($stage['not_requested_reason'] ?? null) && $stage['status'] === 'returned') {
                $notRequested++;
            } elseif ($stage['calls'] === [] || ($stage['status'] ?? null) === 'started') {
                $unmeasured++;
            }
            foreach ($stage['calls'] as $call) {
                if (($call['status'] ?? null) === 'blocked' && ($call['dispatched'] ?? null) === false) {
                    continue;
                }
                $requests = $call['requests'] ?? [];
                $complete = $requests !== [] && ($call['status'] ?? null) !== 'started';
                foreach ($requests as $request) {
                    $in = $request['input_tokens'] ?? null;
                    $out = $request['output_tokens'] ?? null;
                    $complete = $complete && ($request['source'] ?? null) === 'http' && in_array($request['status'] ?? null, ['response_received', 'provider_error'], true) && is_int($in) && $in >= 0 && is_int($out) && $out >= 0;
                    if (is_int($in) && $in >= 0) {
                        $input = ($input ?? 0) + $in;
                    }
                    if (is_int($out) && $out >= 0) {
                        $output = ($output ?? 0) + $out;
                    }
                }
                $unknown += $complete ? 0 : 1;
            }
        }

        return ['known_input_tokens' => $input, 'known_output_tokens' => $output, 'unknown_calls' => $unknown, 'unmeasured_stages' => $unmeasured, 'not_requested_stages' => $notRequested];
    }
}
