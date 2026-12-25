<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Code;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\ViewData;

final readonly class GraphRecord
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.graph-record';

    public array $body;

    /**
     * @param  list<array{relation: string, label: string, press: string}>  $outgoing
     * @param  list<array{relation: string, label: string, press: string}>  $incoming
     */
    public function __construct(
        array $node,
        array $outgoing = [],
        array $incoming = [],
        ?array $source = null,
        public ?string $ref = null,
    ) {
        $links = fn (array $edges, callable $words) => $edges === []
            ? [new Line('None', 'MUTED')]
            : array_map(fn (array $edge) => new Line($words($edge), 'LINK', $edge['press']), $edges);
        $this->body = [new Notice([
            new Chip(strtoupper($node['type'] ?? 'node')),
            new Line($node['label'] ?? $node['id'], 'STRONG'),
            new Line('ID: '.($node['id'] ?? ''), 'SMALL'),
            new Line('Outgoing ('.count($outgoing).')', 'SUBHEADING'),
            ...$links($outgoing, fn (array $edge) => "→ {$edge['relation']} {$edge['label']}"),
            new Line('Incoming ('.count($incoming).')', 'SUBHEADING'),
            ...$links($incoming, fn (array $edge) => "← {$edge['label']} {$edge['relation']}"),
            ...($source === null ? [] : [
                new Line("Source Code ({$source['path']})", 'SUBHEADING'),
                new Chip(($source['source_kind'] ?? 'live_preview') === 'frozen_indexed_node' ? 'Frozen indexed source' : 'Live workspace preview (not citation evidence)'),
                new Code($source['lines']),
            ]),
        ])];
    }
}
