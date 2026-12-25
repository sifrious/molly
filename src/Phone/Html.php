<?php

namespace Sifrious\Molly\Phone;

final class Html
{
    private const array ICONS = [
        'chevron.right' => '›', 'chevron.down' => '⌄', 'chevron.up' => '⌃', 'chevron.left' => '‹', 'back' => '‹', 'forward' => '›', 'close' => '×', 'check' => '✓', 'search' => '⌕',
        'info' => 'ⓘ', 'menu' => '≡', 'more' => '⋯', 'list' => '☰', 'file' => '▤', 'folder' => '▣', 'refresh' => '↻', 'add' => '+', 'delete' => '−', 'image' => '▧', 'share' => '↗',
        'person' => '☺', 'warning' => '△', 'history' => '◷', 'clock' => '◷', 'message' => '✉', 'phone' => '▯', 'settings' => '⚙', 'edit' => '✎', 'download' => '↓', 'upload' => '↑',
    ];

    public static function icons(): array
    {
        return array_keys(self::ICONS);
    }

    public static function nodes(array $nodes): string
    {
        return implode('', array_map(fn (string|array $node) => is_string($node) ? e(preg_replace('/\s+/', ' ', $node)) : self::node($node), $nodes));
    }

    private static function node(array $node): string
    {
        $with = $node['attributes'];
        if ($node['tag'] === 'radio-group') {
            $node['children'] = array_map(fn (string|array $child) => is_array($child) && $child['tag'] === 'radio'
                ? ['attributes' => [...$child['attributes'], 'selected' => (string) $child['attributes']['value'] === (string) ($with['value'] ?? '')]] + $child
                : $child, $node['children']);
        }
        $inside = self::nodes($node['children']);

        return match ($node['tag']) {
            'column', 'refreshable' => self::box($node, 'n-column', $inside),
            'row' => self::box($node, 'n-row', $inside),
            'stack' => self::box($node, 'n-stack', $inside),
            'scroll-view' => self::box($node, empty($with['horizontal']) ? 'n-scroll' : 'n-scroll n-scroll--across', $inside),
            'pressable' => self::box($node, 'n-column n-press', $inside),
            'spacer' => self::box($node, 'n-spacer', ''),
            'divider' => self::box($node, 'n-divider', ''),
            'text' => self::text($node),
            'icon' => '<span class="n-icon" aria-hidden="true"'.self::style($with, 'font-size:'.((int) ($with['size'] ?? 16)).'px').self::hooks($with).'>'.e(self::ICONS[$with['name']] ?? '•').'</span>',
            'image' => '<img class="n-image" src="'.e($with['src'] ?? '').'" alt="'.e($with['alt'] ?? '').'"'.self::style($with).self::hooks($with).'>',
            'button' => self::box($node, 'n-button n-button--'.e($with['variant'] ?? 'primary').' n-button--'.e($with['size'] ?? 'md').(empty($with['disabled']) ? '' : ' n-off'), (empty($with['icon']) ? '' : e(self::ICONS[$with['icon']] ?? '•').' ').e($with['label'] ?? '')),
            'outlined-text-input' => self::field($node, empty($with['multiline']) ? 'n-input' : 'n-input n-input--area'),
            'select' => self::field($node, 'n-input n-input--select'),
            'toggle' => self::choice($node, 'n-switch'),
            'checkbox' => self::choice($node, 'n-check'),
            'radio-group' => self::box($node, 'n-column', self::label($with).$inside),
            'radio' => self::choice($node, 'n-radio'),
            'progress-bar' => self::box($node, 'n-bar', '<span style="width:'.round(100 * min(1, max(0, (float) ($with['value'] ?? 0)))).'%"></span>'),
            'activity-indicator' => self::box($node, 'n-spinner', ''),
            'accordion' => '<details class="n-accordion"'.(empty($with['expanded']) ? '' : ' open').self::style($with).self::hooks($with).'>'.$inside.'</details>',
            'accordion-header' => '<summary class="n-accordion__header"'.self::style($with).self::hooks($with).'>'.$inside.'</summary>',
            'accordion-content' => self::box($node, 'n-accordion__content', $inside),
            'modal', 'bottom-sheet' => self::box($node, 'n-sheet'.(empty($with['visible']) ? ' n-sheet--closed' : ''), (isset($with['title']) ? '<strong>'.e($with['title']).'</strong>' : '').$inside),
            default => throw new UnreadableTwin("The preview cannot draw native:{$node['tag']}."),
        };
    }

    private static function box(array $node, string $class, string $inside): string
    {
        return '<div class="'.$class.'"'.self::style($node['attributes']).self::hooks($node['attributes']).'>'.$inside.'</div>';
    }

    private static function text(array $node, bool $run = false): string
    {
        $with = $node['attributes'];
        $lines = (int) ($with['max-lines'] ?? 0);

        return '<span class="n-text'.($lines > 0 ? ' n-text--clamp' : '').'"'.self::style($with, $lines > 0 ? '-webkit-line-clamp:'.$lines : '').self::hooks($with).'>'.self::inline($node['children'], $with, $run).'</span>';
    }

    private static function inline(array $children, array $with, bool $run): string
    {
        if (preg_match('/whitespace-pre/', (string) ($with['class'] ?? '')) === 1) {
            return implode('', array_map(fn (string|array $child) => is_string($child) ? e($child) : self::node($child), $children));
        }

        $inside = implode('', array_map(fn (string|array $child) => is_array($child) && $child['tag'] === 'text' ? self::text($child, true) : self::nodes([$child]), $children));

        return $run ? $inside : trim($inside);
    }

    private static function field(array $node, string $class): string
    {
        $with = $node['attributes'];
        $value = (string) ($with['value'] ?? '');

        return self::box($node, 'n-field'.(empty($with['disabled']) ? '' : ' n-off'), self::label($with)
            .'<span class="'.$class.(empty($with['is-error']) ? '' : ' n-input--error').'">'.($value === '' ? '<span class="n-hint">'.e($with['placeholder'] ?? '').'&nbsp;</span>' : e($value)).'</span>'
            .(empty($with['supporting']) ? '' : '<span class="n-support'.(empty($with['is-error']) ? '' : ' n-support--error').'">'.e($with['supporting']).'</span>'));
    }

    private static function choice(array $node, string $class): string
    {
        $with = $node['attributes'];
        $on = $node['tag'] === 'radio' ? ! empty($with['selected']) : ! empty($with['value']);

        return self::box($node, 'n-choice'.(empty($with['disabled']) ? '' : ' n-off'), '<span class="'.$class.($on ? ' is-on' : '').'"></span><span>'.e($with['label'] ?? '').(empty($with['supporting']) ? '' : '<small>'.e($with['supporting']).'</small>').'</span>');
    }

    private static function label(array $with): string
    {
        return empty($with['label']) ? '' : '<span class="n-label">'.e($with['label']).'</span>';
    }

    private static function style(array $with, string $more = ''): string
    {
        $style = trim(Classes::style((string) ($with['class'] ?? '')).';'.$more, ';');

        return $style === '' ? '' : ' style="'.e($style).'"';
    }

    private static function hooks(array $with): string
    {
        $press = $with['@press'] ?? $with['@change'] ?? null;

        return (empty($with['ref']) ? '' : ' data-ref="'.e($with['ref']).'"')
            .(empty($press) ? '' : ' data-press="'.e($press).'" title="Calls '.e($press).'"')
            .(empty($with['a11y-label']) ? '' : ' aria-label="'.e($with['a11y-label']).'"');
    }
}
