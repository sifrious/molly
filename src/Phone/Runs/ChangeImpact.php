<?php

namespace Sifrious\Molly\Phone\Runs;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Code;
use Sifrious\Molly\Phone\Base\Facts;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class ChangeImpact
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.runs.change-impact';

    private const array SECTIONS = [
        'changed_directly' => 'Changed directly',
        'affected_context' => 'Affected context',
        'tests_contracts' => 'Tests and contracts',
        'unknown_impact' => 'Unknown impact',
        'visual_changes' => 'Visual changes',
    ];

    private const array HINTS = [
        'affected_context' => 'Affected context does not mean broken. These items reference changed nodes but have not been proven faulty.',
        'unknown_impact' => 'Unknown impact stays unknown. Molly does not invent authoritative edges for unproven relationships.',
    ];

    private const array TONES = [
        'added' => 'passed', 'removed' => 'failed', 'changed' => 'review',
        'current' => 'passed', 'stale' => 'review', 'partially_updated' => 'review', 'unavailable' => 'failed',
        'verified' => 'passed', 'review_required' => 'review', 'blocked' => 'failed',
    ];

    public Stack $content;

    /** @param  array<string, mixed>  $delta  what GraphDeltaView::toArray() returns */
    public function __construct(array $delta, string $section = 'changed_directly', ?string $selected = null)
    {
        $items = $delta['sections'][$section] ?? [];
        $provenance = $delta['provenance'];
        $revisions = array_filter(['Before' => $delta['before_revision'] ?? null, 'After' => $delta['after_revision'] ?? null]);

        $this->content = new Stack([
            new Wrap(array_map(
                fn (string $key, string $label) => new Button($label.' ('.count($delta['sections'][$key]).')', Press::call('selectSection', $key), ghost: $key !== $section),
                array_keys(self::SECTIONS),
                self::SECTIONS,
            )),
            $revisions === [] ? null : new Facts(self::mono($revisions)),
            new Line(self::SECTIONS[$section], 'HEADING'),
            isset(self::HINTS[$section]) ? new Line(self::HINTS[$section], 'MUTED') : null,
            new Rows(array_map(fn (array $item) => self::row($item, $item['id'] === $selected), $items), empty: 'No items in this section.'),
            in_array($selected, array_column($items, 'id'), true) ? null : new Line('Select an item to see its details, fields, and before/after state.', 'MUTED'),
            new Fold('Provenance', new Facts([
                ...self::mono(['Pack hash' => $provenance['pack_hash']]),
                'Package' => $provenance['package'],
                ...array_filter(['Version' => $provenance['exact_version'] ?? null]),
                ...self::mono(array_filter([
                    'Repository revision' => $provenance['repository_revision'] ?? null,
                    'Documentation revision' => $provenance['documentation_revision'] ?? null,
                ])),
            ])),
        ]);
    }

    private static function row(array $item, bool $open): Row
    {
        return new Row(
            [
                new Line($item['key'], 'STRONG'),
                new Wrap([self::chip($item['change']), self::chip($item['freshness'])]),
                new Line($item['type'].(empty($item['source_path']) ? '' : ' · '.$item['source_path']), 'SMALL'),
            ],
            press: Press::call('selectItem', $item['id']),
            selected: $open,
            more: $open ? self::details($item) : null,
        );
    }

    private static function details(array $item): Plate
    {
        $fields = $item['fields'];
        $compared = isset($fields['before'], $fields['after']);
        $listed = $compared ? array_diff_key($fields, ['before' => true, 'after' => true]) : $fields;

        return new Plate($item['key'], [
            new Facts([
                'ID' => new Line($item['id'], 'MONO'),
                'Type' => $item['type'],
                'Change' => new Wrap(self::chip($item['change'])),
                'Freshness' => new Wrap(self::chip($item['freshness'])),
                'Verification' => new Wrap(self::chip($item['verification'])),
                ...self::mono(array_filter(['Source path' => $item['source_path'] ?? null])),
                ...(empty($item['source_url']) ? [] : ['Source URL' => new Line($item['source_url'], 'LINK', Press::open($item['source_url']))]),
            ]),
            $listed === [] ? null : [new Line('Fields', 'SUBHEADING'), new Facts(array_map(fn (mixed $value) => is_array($value) ? self::json($value) : $value, $listed))],
            $compared ? [new Line('Before / After', 'SUBHEADING'), new Facts(['Before' => self::json($fields['before']), 'After' => self::json($fields['after'])])] : null,
        ]);
    }

    private static function chip(string $value): Chip
    {
        return new Chip(str_replace('_', ' ', $value), self::TONES[$value] ?? 'unknown');
    }

    private static function json(mixed $value): Code
    {
        return new Code(json_encode($value, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES));
    }

    private static function mono(array $facts): array
    {
        return array_map(fn (string $value) => new Line($value, 'MONO'), $facts);
    }
}
