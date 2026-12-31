<?php

namespace Sifrious\Molly\Inference;

/**
 * The provider and model one model call uses. The provider is a Prism provider name, such as
 * ollama, anthropic or gemini, and the model is that provider's model name.
 */
final readonly class ModelTarget
{
    public function __construct(
        public string $provider,
        public ?string $model,
    ) {}

    /**
     * A target from a config or workflow value: ['provider' => ..., 'model' => ...].
     * A missing or blank provider means ollama. A missing or blank model means not set.
     *
     * @param  array<string, mixed>|null  $value
     */
    public static function fromArray(?array $value): ?self
    {
        if ($value === null) {
            return null;
        }
        $provider = is_string($value['provider'] ?? null) && trim($value['provider']) !== '' ? strtolower(trim($value['provider'])) : 'ollama';
        $model = is_string($value['model'] ?? null) && trim($value['model']) !== '' ? trim($value['model']) : null;

        return new self($provider, $model);
    }

    /**
     * @return array{provider: string, model: string|null}
     */
    public function toArray(): array
    {
        return ['provider' => $this->provider, 'model' => $this->model];
    }
}
