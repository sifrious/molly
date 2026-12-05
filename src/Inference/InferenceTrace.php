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

    private string $path;

    private function __construct(private string $directory, string $stage)
    {
        $id = bin2hex(random_bytes(16));
        $this->path = $directory.'/'.$id.'.json';
        $this->record = [
            'schema_version' => 1,
            'id' => $id,
            'stage' => $stage,
            'status' => 'started',
            'started_at' => gmdate('c'),
            'finished_at' => null,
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
    public static function within(string $directory, string $stage, Closure $work, ?array &$evidence = null): mixed
    {
        $previous = self::$active;
        $trace = self::$active = new self($directory, $stage);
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
        $attempt = new InferenceAttempt($stage, $provider, $model, fn () => $trace->write());
        $trace->calls[] = $attempt;
        $previous = self::$attempt;
        self::$attempt = $attempt;
        try {
            self::listen();
            $trace->write();
            $result = $work($attempt);
            $attempt->finish();

            return $result;
        } catch (Throwable $exception) {
            $attempt->finish(InferenceAttempt::failure($exception));

            throw $exception;
        } finally {
            self::$attempt = $previous;
        }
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
                $record = json_decode((string) file_get_contents($path), true, flags: JSON_THROW_ON_ERROR);
                if (! is_array($record) || ($record['schema_version'] ?? null) !== 1 || basename($path) !== ($record['id'] ?? '').'.json' || ! is_array($record['calls'] ?? null)) {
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

    private static function subtotals(array $stages): array
    {
        $input = $output = null;
        $unknown = $unmeasured = 0;
        foreach ($stages as $stage) {
            if ($stage['calls'] === [] || ($stage['status'] ?? null) === 'started') {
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
                    $complete = $complete && is_int($in) && $in >= 0 && is_int($out) && $out >= 0;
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

        return ['known_input_tokens' => $input, 'known_output_tokens' => $output, 'unknown_calls' => $unknown, 'unmeasured_stages' => $unmeasured];
    }
}
