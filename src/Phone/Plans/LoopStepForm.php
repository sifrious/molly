<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Choice;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class LoopStepForm
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.loop-step-form';

    private const array HOOKS = ['before_implement' => 'Before Implement', 'during_implement' => 'During Implement', 'after_verify' => 'After Verify', 'before_repair' => 'Before Repair', 'custom_stage' => 'Custom Stage'];

    public array $body;

    public function __construct(
        ?string $id = null,
        array $step = [],
        public ?string $ref = null,
    ) {
        $new = $id === null;
        $set = fn (string $field) => Press::set($new ? $field : "steps.{$id}.{$field}");
        $scopes = $new
            ? ['install' => 'Install (all runs)', 'project' => 'Project (repo name or path)', 'subset' => 'Subset (path glob or task prefix)']
            : ['install' => 'Install (all runs)', 'project' => 'Project (repo)', 'subset' => 'Subset (glob / task)'];
        $this->body = [
            new Field('Name', $set('name'), $step['name'] ?? '', placeholder: $new ? 'e.g. Enforce the commit author' : null),
            new Choice('Scope', array_values($scopes), $set('scope_kind'), $scopes[$step['scope_kind'] ?? 'install'] ?? $scopes['install']),
            new Field('Scope value', $set('scope_value'), $step['scope_value'] ?? '', placeholder: $new ? 'molly or crates/molly-core/** or ABC-12' : null),
            new Choice('Hook stage', array_values(self::HOOKS), $set('hook'), self::HOOKS[$step['hook'] ?? 'before_implement'] ?? self::HOOKS['before_implement']),
            new Field('Order', $set('order'), (string) ($step['order'] ?? 0), keyboard: 'number'),
            new Field($new ? 'Model override (optional)' : 'Model override', $set('model'), $step['model'] ?? '', placeholder: $new ? 'e.g. qwen3:32b' : null),
            new Field($new ? 'Instructions injected into the agentic loop' : 'Instructions', $set('instructions'), $step['instructions'] ?? '', lines: 3, placeholder: $new ? 'Specific rules, conventions, or verification checklist for this scope...' : null),
            $new ? new Button('Add step', Press::call('store')) : new Button('Save changes', Press::call('update', $id)),
        ];
    }
}
