<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class LoopStep
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.loop-step';

    public array $body;

    public function __construct(
        array $step,
        bool $first = false,
        bool $last = false,
        public ?string $ref = null,
    ) {
        $id = $step['id'];
        $enabled = $step['enabled'] ?? true;
        $value = $step['scope_value'] ?? '';
        $this->body = [new Notice([
            new Line('#'.($step['order'] ?? 0)." · {$step['name']}", 'STRONG'),
            new Wrap([
                new Chip(strtoupper($step['scope_kind'] ?? 'install').($value === '' ? '' : ": {$value}")),
                new Chip($step['hook'] ?? 'before_implement'),
                ...(empty($step['model']) ? [] : [new Chip("model: {$step['model']}")]),
                ...($enabled ? [] : [new Chip('DISABLED', 'stopped')]),
            ]),
            new Written($step['instructions'] ?? ''),
            new Wrap([
                new Button($enabled ? 'Disable' : 'Enable', Press::call('toggle', $id), true),
                new Button('Move up', Press::call('move', $id, 'up'), true, $first),
                new Button('Move down', Press::call('move', $id, 'down'), true, $last),
                new Button('Delete', Press::call('destroy', $id), true),
            ]),
            new Fold('Edit step', new LoopStepForm($id, $step)),
        ])];
    }
}
