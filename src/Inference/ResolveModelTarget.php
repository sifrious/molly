<?php

namespace Sifrious\Molly\Inference;

use Sifrious\Molly\Settings\RunSettings;

/**
 * Choose the provider and model for one model call.
 *
 * The first layer that names a model wins, in this order: the step, the group that holds the
 * step, the workflow, then the run settings. The run settings already layer the Orb, the task's
 * overrides, the application (config/molly.php, filled by MOLLY_LOCAL_MODEL), the machine and
 * the defaults, so MOLLY_LOCAL_MODEL stays the global default model.
 *
 * The provider comes from the layer that named the model when that layer names one, else from
 * molly.provider (MOLLY_PROVIDER), which is ollama unless it is set. A step or group can
 * therefore move to another provider and model without changing the default.
 *
 * Step, group and workflow layers are the seam for per-step and per-group model choice
 * (MME-10168, MME-10164). Callers that have no such config pass nothing and get the default.
 */
final class ResolveModelTarget
{
    public const DEFAULT_PROVIDER = 'ollama';

    /**
     * @param  array<string, mixed>|ModelTarget|null  $step
     * @param  array<string, mixed>|ModelTarget|null  $group
     * @param  array<string, mixed>|ModelTarget|null  $workflow
     */
    public function handle(RunSettings $settings, array|ModelTarget|null $step = null, array|ModelTarget|null $group = null, array|ModelTarget|null $workflow = null): ModelTarget
    {
        $layers = [
            $this->target($step),
            $this->target($group),
            $this->target($workflow),
        ];

        foreach ($layers as $layer) {
            if ($layer !== null && $layer->model !== null) {
                return new ModelTarget($layer->provider, $layer->model);
            }
        }

        $model = is_string($settings->model) && trim($settings->model) !== '' ? $settings->model : null;

        return new ModelTarget($this->defaultProvider(), $model);
    }

    public function defaultProvider(): string
    {
        $provider = config('molly.provider');

        return is_string($provider) && trim($provider) !== '' ? strtolower(trim($provider)) : self::DEFAULT_PROVIDER;
    }

    /**
     * @param  array<string, mixed>|ModelTarget|null  $value
     */
    private function target(array|ModelTarget|null $value): ?ModelTarget
    {
        if (is_array($value) && (! is_string($value['provider'] ?? null) || trim($value['provider']) === '')) {
            $value['provider'] = $this->defaultProvider();
        }

        return $value instanceof ModelTarget ? $value : ModelTarget::fromArray($value);
    }
}
