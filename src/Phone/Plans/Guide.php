<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Bullets;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Guide
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.guide';

    public array $body;

    public function __construct(
        string $version,
        array $steps,
        array $sources,
        array $edges,
        array $titles,
        public ?string $ref = null,
    ) {
        $this->body = [
            new Heading('Planning guide', lede: 'The bundled guide connects planning questions to source excerpts. The questions help you define small tasks. The guide does not inspect your repository or generate an assessment.'),
            new Line("Guide version {$version}."),
            new Line('Start a plan', 'LINK', Press::open('/molly/plans/create')),
            new Line('Questions', 'HEADING'),
            new Bullets(array_map(fn (array $step) => [
                new Line($step['title'], 'SUBHEADING'),
                $step['question'],
                new Line($step['help'], 'SOFT'),
                new Bullets(array_map(fn (string $source) => $titles["source:{$source}"], $step['source_ids'])),
            ], $steps), true),
            new Line('Source excerpts', 'HEADING'),
            new Line('Each excerpt records its source and revision. Check the version used by your project before applying an API example.'),
            ...array_map(fn (array $source) => new SourceExcerpt($source['id'], $source['title'], $source['url'], $source['revision'], $source['content']), $sources),
            new Line('Connections', 'HEADING'),
            new Rows(array_map(fn (array $edge) => new Row(new Line($titles[$edge['from']], 'STRONG'), [
                'Connection' => $edge['relation'] === 'next' ? 'Next question' : 'Consult source',
                'To' => $titles[$edge['to']],
            ]), $edges), 'Question order and source references'),
        ];
    }
}
