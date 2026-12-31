<?php

namespace Sifrious\Molly\Inference;

use Closure;
use Illuminate\Http\Client\Events\ConnectionFailed;
use Illuminate\Http\Client\Events\RequestSending;
use Illuminate\Http\Client\Events\ResponseReceived;
use Illuminate\Http\Client\Response;
use Throwable;

/** A transport invocation, not a verification result. Never store payloads or exception text. */
final class InferenceAttempt
{
    private array $record;

    private int $started;

    private array $requestStarts = [];

    public function __construct(string $stage, string $provider, ?string $model, private Closure $changed)
    {
        $this->started = hrtime(true);
        $this->record = [
            'id' => bin2hex(random_bytes(16)),
            'stage' => $stage,
            'provider' => $provider,
            'requested_model' => self::name($model),
            'reported_model' => null,
            'pre_call_model' => null,
            'status' => 'started',
            'dispatched' => false,
            'started_at' => gmdate('c'),
            'latency_ms' => null,
            'failure_code' => null,
            'requests' => [],
            'sdk_usage' => null,
            'done_reason' => null,
            'amp_events' => [],
        ];
    }

    public function modelFacts(string $model, mixed $loaded, mixed $installed, mixed $available): void
    {
        $loaded = is_array($loaded) ? $loaded : [];
        $installed = is_array($installed) ? $installed : [];
        $digest = $loaded['digest'] ?? $installed['digest'] ?? null;
        $this->record['pre_call_model'] = [
            'name' => self::name($loaded['name'] ?? $installed['name'] ?? $model),
            'digest' => is_string($digest) && preg_match('/\\A(?:sha256:)?[a-fA-F0-9]{64}\\z/', $digest) === 1 ? $digest : null,
            'source' => $loaded !== [] ? 'api/ps' : ($installed !== [] ? 'api/tags' : 'unavailable'),
            'loaded_size_bytes' => self::count($loaded['size_bytes'] ?? null),
            'loaded_vram_bytes' => self::count($loaded['size_vram_bytes'] ?? null),
            'installed_size_bytes' => self::count($installed['size_bytes'] ?? null),
            'available_memory_bytes' => self::count($available),
            'captured_at' => gmdate('c'),
        ];
        ($this->changed)();
    }

    public function dispatch(): void
    {
        $this->record['dispatched'] = true;
        ($this->changed)();
    }

    public function finish(?string $failure = null): void
    {
        $this->record['status'] = $failure === null ? 'returned' : ($this->record['dispatched'] ? 'failed' : 'blocked');
        $this->record['failure_code'] = $failure;
        $this->record['latency_ms'] = self::elapsed($this->started);
        ($this->changed)();
    }

    public function toArray(): array
    {
        return $this->record;
    }

    /** Only the exact configured inference endpoint; never count /api/ps, /api/tags, etc. */
    public function event(object $event): void
    {
        if (! $this->record['dispatched'] || ! $this->matches($event->request->method(), $event->request->url())) {
            return;
        }

        if ($event instanceof RequestSending) {
            $this->startRequest();
        } elseif ($event instanceof ResponseReceived) {
            $this->received($event->response);
        } elseif ($event instanceof ConnectionFailed) {
            $index = $this->pending();
            $this->completeRequest($index, ['status' => 'connection_failed']);
        }
    }

    private function matches(string $method, string $url): bool
    {
        $endpoint = match ($this->record['provider']) {
            'ollama' => rtrim((string) config('ai.providers.ollama.url', 'http://localhost:11434'), '/').'/api/chat',
            'typesafe' => rtrim((string) config('ai.providers.typesafe.url', 'https://api.typesafe.ai/v1'), '/').'/systemone',
            default => null,
        };

        return $endpoint !== null && strtoupper($method) === 'POST' && $url === $endpoint;
    }

    private function startRequest(bool $timed = true): int
    {
        $index = count($this->record['requests']);
        $this->requestStarts[$index] = $timed ? hrtime(true) : null;
        $this->record['requests'][] = [
            'number' => $index + 1,
            'status' => 'started',
            'http_status' => null,
            'reported_model' => null,
            'input_tokens' => null,
            'output_tokens' => null,
            'cache_read_input_tokens' => null,
            'provider_duration_ns' => null,
            'latency_ms' => null,
            'source' => 'http',
        ];
        ($this->changed)();

        return $index;
    }

    private function pending(): int
    {
        $index = array_key_last($this->record['requests']);

        return $index !== null && $this->record['requests'][$index]['status'] === 'started'
            ? $index
            : $this->startRequest(false);
    }

    private function received(Response $response, string $source = 'http'): void
    {
        $index = $this->pending();
        $data = $response->json();
        $data = is_array($data) ? $data : [];
        $usage = is_array($data['usage'] ?? null) ? $data['usage'] : [];
        $local = $this->record['provider'] === 'ollama';
        $model = self::name($local ? ($data['model'] ?? null) : ($data['routing']['model'] ?? $data['model'] ?? null));
        $this->record['reported_model'] = $model ?? $this->record['reported_model'];
        $this->completeRequest($index, [
            'status' => $response->successful() && $data !== [] && ! isset($data['error']) ? 'response_received' : 'provider_error',
            'source' => $source,
            'http_status' => $response->status(),
            'reported_model' => $model,
            'input_tokens' => self::count($local ? ($data['prompt_eval_count'] ?? null) : ($usage['input_tokens'] ?? null)),
            'output_tokens' => self::count($local ? ($data['eval_count'] ?? null) : ($usage['output_tokens'] ?? null)),
            'cache_read_input_tokens' => $local ? self::count($data['prompt_eval_cached_count'] ?? null) : null,
            'provider_duration_ns' => $local ? self::count($data['total_duration'] ?? null) : null,
        ]);
    }

    private function completeRequest(int $index, array $fields): void
    {
        $start = $this->requestStarts[$index] ?? null;
        $this->record['requests'][$index] = array_replace($this->record['requests'][$index], $fields, [
            'latency_ms' => $start === null ? null : self::elapsed($start),
        ]);
        ($this->changed)();
    }

    public function doneReason(?string $reason): void
    {
        $this->record['done_reason'] = self::name($reason);
        ($this->changed)();
    }

    /**
     * SDK usage is kept separately: its zero defaults cannot establish provider-reported counts.
     * The raw response is a fallback for clients whose HTTP events were not observed.
     */
    public function sdk(object $response): void
    {
        $usage = $response->usage ?? null;
        if (is_object($usage)) {
            $this->record['sdk_usage'] = [
                'input_tokens' => self::count($usage->inputTokens ?? $usage->promptTokens ?? null),
                'output_tokens' => self::count($usage->outputTokens ?? $usage->completionTokens ?? null),
                'cache_read_input_tokens' => self::count($usage->cacheReadInputTokens ?? null),
                'cache_write_input_tokens' => self::count($usage->cacheWriteInputTokens ?? null),
                'reasoning_tokens' => self::count($usage->reasoningTokens ?? $usage->thoughtTokens ?? null),
                'model' => self::name($response->meta->model ?? null),
                'source' => 'sdk_defaults_possible',
            ];
        }
        $last = end($this->record['requests']);
        if (($last === false || $last['status'] === 'started') && ($response->raw ?? null) instanceof Response) {
            $this->received($response->raw, 'sdk_raw');
        }
        ($this->changed)();
    }

    /**
     * Preserve reported Amp event counters but do not sum them: assistant and terminal
     * events can overlap and the CLI does not promise complete aggregate usage.
     */
    public function amp(string $output): void
    {
        if (strlen($output) > 2 * 1024 * 1024) {
            return;
        }
        foreach (explode("\n", trim($output)) as $line) {
            $event = json_decode($line, true);
            $kind = $event['type'] ?? null;
            if (! in_array($kind, ['assistant', 'result'], true)) {
                continue;
            }
            $message = $kind === 'assistant' ? ($event['message'] ?? []) : $event;
            $message = is_array($message) ? $message : [];
            $usage = is_array($message['usage'] ?? null) ? $message['usage'] : [];
            $model = self::name($message['model'] ?? null);
            $this->record['amp_events'][] = [
                'kind' => $kind,
                'reported_model' => $model,
                'input_tokens' => self::count($usage['input_tokens'] ?? null),
                'output_tokens' => self::count($usage['output_tokens'] ?? null),
                'cache_read_input_tokens' => self::count($usage['cache_read_input_tokens'] ?? null),
                'cache_creation_input_tokens' => self::count($usage['cache_creation_input_tokens'] ?? null),
            ];
            $this->record['reported_model'] = $model ?? $this->record['reported_model'];
        }
        ($this->changed)();
    }

    public static function failure(Throwable $exception): string
    {
        return preg_match('/\A([A-Z][A-Z0-9_]{2,63}): /', $exception->getMessage(), $match) === 1
            ? $match[1]
            : 'INFERENCE_FAILED';
    }

    private static function count(mixed $value): ?int
    {
        return is_int($value) && $value >= 0 ? $value : null;
    }

    private static function name(mixed $value): ?string
    {
        return is_string($value) && preg_match('~\A[A-Za-z0-9][A-Za-z0-9_.:/@+-]{0,159}\z~', $value) === 1 ? $value : null;
    }

    private static function elapsed(int $start): int
    {
        return intdiv(hrtime(true) - $start, 1_000_000);
    }
}
