<?php

namespace Sifrious\Molly\Phone;

final class Elements
{
    private const array EVERY = ['class', 'ref', 'key', 'a11y-label', 'a11y-hint'];

    private const array FIELD = ['value', 'label', 'placeholder', 'supporting', 'is-error', 'disabled', '@change'];

    private const array ACCEPTS = [
        'column' => ['@press'],
        'row' => ['@press'],
        'stack' => [],
        'scroll-view' => ['horizontal'],
        'refreshable' => ['@refresh'],
        'spacer' => [],
        'divider' => [],
        'text' => ['max-lines', '@press'],
        'icon' => ['name', 'size'],
        'image' => ['src', 'alt'],
        'pressable' => ['@press', '@longPress', 'disabled'],
        'button' => ['label', 'variant', 'size', 'icon', 'icon-trailing', 'disabled', 'loading', '@press'],
        'outlined-text-input' => [...self::FIELD, 'keyboard', 'multiline', 'min-lines', 'max-lines', 'max-length', 'read-only', 'secure', 'submit-label', 'leading-icon', 'autocapitalize', '@submit'],
        'select' => [...self::FIELD, 'options'],
        'toggle' => ['value', 'label', 'disabled', '@change'],
        'checkbox' => ['value', 'label', 'supporting', 'disabled', '@change'],
        'radio-group' => ['value', 'label', 'disabled', '@change'],
        'radio' => ['value', 'label', 'disabled'],
        'progress-bar' => ['value', 'indeterminate'],
        'activity-indicator' => ['size'],
        'accordion' => ['expanded'],
        'accordion-header' => [],
        'accordion-content' => [],
        'modal' => ['visible', 'dismissible', '@dismiss'],
        'bottom-sheet' => ['visible', 'title', 'detents', '@dismiss'],
    ];

    private const array NEEDS = ['image' => ['src', 'alt'], 'icon' => ['name'], 'button' => ['label'], 'pressable' => ['@press'], 'select' => ['options'], 'radio' => ['value', 'label']];

    public static function names(): array
    {
        return array_keys(self::ACCEPTS);
    }

    public static function problems(array $node): array
    {
        $tag = $node['tag'];
        if (! isset(self::ACCEPTS[$tag])) {
            return ["native:{$tag} is not an element the phone twins use"];
        }
        $given = array_keys($node['attributes']);
        $problems = array_map(fn (string $name) => "native:{$tag} takes no {$name}", array_diff($given, self::EVERY, self::ACCEPTS[$tag]));
        $missing = array_filter(self::NEEDS[$tag] ?? [], fn (string $name) => ($node['attributes'][$name] ?? '') === '');

        return [
            ...array_values($problems),
            ...array_values(array_map(fn (string $name) => "native:{$tag} needs {$name}", $missing)),
            ...($tag !== 'icon' || in_array($node['attributes']['name'] ?? '', Html::icons(), true) ? [] : ["native:icon has no icon named {$node['attributes']['name']}"]),
            ...array_map(fn (string $class) => "native:{$tag} uses {$class}, which the native renderer drops or the theme does not name", Classes::unsupported((string) ($node['attributes']['class'] ?? ''))),
        ];
    }
}
