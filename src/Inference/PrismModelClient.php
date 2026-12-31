<?php

namespace Sifrious\Molly\Inference;

use GuzzleHttp\Psr7\Utils;
use Illuminate\Http\Client\Factory;
use Illuminate\Http\Client\Response;
use Illuminate\JsonSchema\JsonSchemaTypeFactory;
use Laravel\Ai\Attributes\MaxTokens;
use Laravel\Ai\Contracts\Agent;
use Laravel\Ai\Contracts\HasStructuredOutput;
use Laravel\Ai\Exceptions\AiException;
use Laravel\Ai\Gateway\Concerns\DecodesStructuredOutput;
use Laravel\Ai\ObjectSchema;
use Prism\Prism\Exceptions\PrismStructuredDecodingException;
use Prism\Prism\Facades\Prism;
use Prism\Prism\Schema\RawSchema;
use Psr\Http\Message\RequestInterface;
use Psr\Http\Message\ResponseInterface;
use ReflectionClass;
use stdClass;
use TypeError;
use WeakMap;

/**
 * Sends one structured model call through Prism to the provider and model of a ModelTarget.
 * The agent's instructions and schema are the same ones the Laravel AI agents declare, so the
 * model gets the same system prompt, schema instruction and JSON format as before.
 */
class PrismModelClient
{
    use DecodesStructuredOutput;

    /** @var list<stdClass> */
    private static array $captures = [];

    /** @var WeakMap<object, true>|null */
    private static ?WeakMap $listeners = null;

    /**
     * @return array{structured: array<string, mixed>, response: object, done_reason: string|null}
     */
    public function structured(Agent $agent, string $input, ModelTarget $target, int $timeout): array
    {
        $schema = $agent instanceof HasStructuredOutput
            ? (new ObjectSchema($agent->schema(new JsonSchemaTypeFactory)))->toSchema()
            : null;

        $instructions = (string) $agent->instructions();
        if ($schema !== null) {
            $schemaInstruction = sprintf(
                "You MUST respond EXCLUSIVELY with a JSON object that strictly adheres to the following schema. Do NOT explain or add other content. Validate your response against this schema:\n%s",
                json_encode($schema, JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE),
            );
            $instructions = trim($instructions) === '' ? $schemaInstruction : $instructions."\n\n".$schemaInstruction;
        }

        $providerConfig = [];
        if ($target->provider === 'ollama') {
            // The same loopback URL Molly checks and the hardware probe reads.
            $providerConfig['url'] = (string) config('ai.providers.ollama.url', 'http://localhost:11434');
            $key = config('ai.providers.ollama.key');
            if (is_string($key) && $key !== '') {
                $providerConfig['api_key'] = $key;
            }
        }

        $request = Prism::structured()
            ->using($target->provider, (string) $target->model, $providerConfig)
            ->withSystemPrompt($instructions)
            ->withPrompt($input)
            ->withClientOptions(['timeout' => $timeout, 'connect_timeout' => $timeout]);

        if ($schema !== null) {
            $request->withSchema(new RawSchema('schema_definition', $schema));
        }

        $maxTokens = $this->maxTokens($agent);
        if ($maxTokens !== null) {
            $request->withMaxTokens($maxTokens);
        }

        $capture = new stdClass;
        $capture->response = null;
        $capture->ollama = $target->provider === 'ollama';
        $capture->limited = $maxTokens !== null;
        self::listen();
        self::$captures[] = $capture;
        try {
            $response = null;
            $decoding = null;
            try {
                $response = $request->asStructured();
            } catch (\Throwable $exception) {
                if ($capture->response instanceof Response) {
                    $this->validateOllama($capture->response);
                }
                // When Ollama sent a readable chat envelope, the content decides the result,
                // even if Prism's own decoder rejected that content.
                if (! ($capture->response instanceof Response && $capture->response->successful())
                    && ! $exception instanceof PrismStructuredDecodingException) {
                    throw $exception;
                }
                $decoding = $exception;
            }

            if ($capture->response instanceof Response) {
                $data = $this->validateOllama($capture->response);
                $content = ($data['message'] ?? [])['content'] ?? '';
                $doneReason = $data['done_reason'] ?? null;
                if (! is_string($doneReason)) {
                    $doneReason = isset($response->finishReason) ? $response->finishReason->value : null;
                }

                // Content that is not a JSON object becomes an empty result, which the
                // calling action rejects as GENERATION_INVALID, REVIEW_INVALID or ACCEPTANCE_INVALID.
                return [
                    'structured' => $this->decodeStructuredOutput($content),
                    'response' => $response ?? $this->usage($data),
                    'done_reason' => $doneReason,
                ];
            }

            if ($decoding !== null) {
                return ['structured' => [], 'response' => new stdClass, 'done_reason' => null];
            }

            return ['structured' => is_array($response?->structured) ? $response->structured : [], 'response' => $response ?? new stdClass, 'done_reason' => isset($response->finishReason) ? $response->finishReason->value : null];
        } finally {
            array_pop(self::$captures);
        }
    }

    /** @return array<string, mixed> */
    private function validateOllama(Response $response): array
    {
        if (! $response->successful()) {
            $response->throw();
        }
        $data = json_decode($response->body(), true, flags: JSON_THROW_ON_ERROR);
        if (! is_array($data)) {
            throw new TypeError('The Ollama reply is not a JSON object.');
        }
        if (! $data || isset($data['error'])) {
            // The provider's own error text is not put in the message; translate() names the failure.
            throw new AiException(isset($data['error']) ? 'Ollama Error: reported by the provider' : 'Ollama Error: Unknown Ollama error.');
        }

        $message = $data['message'] ?? [];
        if (! is_array($message)) {
            throw new TypeError('The Ollama message is not an object.');
        }
        $content = $message['content'] ?? '';
        $tools = $message['tool_calls'] ?? [];
        if (! is_string($content) || ! is_array($tools)) {
            throw new TypeError('The Ollama message has an unreadable content or tool list.');
        }
        foreach ($tools as $tool) {
            if (! is_array($tool)) {
                throw new TypeError('The Ollama tool list is unreadable.');
            }
        }

        return $data;
    }

    /** @param array<string, mixed> $data */
    private function usage(array $data): object
    {
        return (object) [
            'usage' => (object) [
                'inputTokens' => $data['prompt_eval_count'] ?? null,
                'outputTokens' => $data['eval_count'] ?? null,
            ],
            'meta' => (object) ['model' => $data['model'] ?? null],
        ];
    }

    private static function listen(): void
    {
        // Middleware also works when the HTTP client has no event dispatcher.
        $http = app(Factory::class);
        self::$listeners ??= new WeakMap;
        if (isset(self::$listeners[$http])) {
            return;
        }
        $http->globalMiddleware(static function (callable $handler): callable {
            return static function (RequestInterface $request, array $options) use ($handler) {
                if (self::$captures === []) {
                    return $handler($request, $options);
                }
                $current = self::$captures[array_key_last(self::$captures)];
                if (! $current->ollama || $request->getMethod() !== 'POST'
                    || ! str_ends_with($request->getUri()->getPath(), '/api/chat')) {
                    return $handler($request, $options);
                }

                if (! $current->limited) {
                    // Leave Ollama's own reply limit in place, as before, rather than Prism's 2048 tokens.
                    $body = json_decode((string) $request->getBody(), true);
                    $request->getBody()->rewind();
                    if (is_array($body) && isset($body['options']) && is_array($body['options'])) {
                        unset($body['options']['num_predict']);
                        if ($body['options'] === []) {
                            unset($body['options']);
                        }
                        $encoded = json_encode($body, JSON_THROW_ON_ERROR);
                        $request = $request
                            ->withBody(Utils::streamFor($encoded), 'application/json')
                            ->withHeader('Content-Length', (string) strlen($encoded));
                    }
                }

                return $handler($request, $options)->then(static function ($response) use ($current) {
                    if ($response instanceof ResponseInterface) {
                        $current->response = new Response($response);
                    }

                    return $response;
                });
            };
        });
        self::$listeners[$http] = true;
    }

    private function maxTokens(Agent $agent): ?int
    {
        foreach ((new ReflectionClass($agent))->getAttributes(MaxTokens::class) as $attribute) {
            $value = $attribute->newInstance()->value ?? null;
            if (is_int($value)) {
                return $value;
            }
        }

        return null;
    }
}
