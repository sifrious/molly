<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Bullets;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\ViewData;

final readonly class LearningStep
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.learning-step';

    public array $body;

    public function __construct(
        string $node,
        string $kind,
        string $why,
        array $citations = [],
        ?string $nextRelationship = null,
        ?string $nextNode = null,
        ?string $exercise = null,
        public ?string $ref = null,
    ) {
        $this->body = array_values(array_filter([
            new Line("{$node} ({$kind})", 'STRONG'),
            new Line($why),
            $citations === [] ? null : new Fold('Citations', new Bullets(array_map(fn (array $citation) => new Line(self::place($citation), 'MONO'), $citations))),
            $nextRelationship === null ? null : new Line("Next: {$nextRelationship}".($nextNode === null ? '' : " → {$nextNode}"), 'SMALL'),
            $exercise === null ? null : new Notice($exercise),
        ]));
    }

    private static function place(array $citation): string
    {
        $end = $citation['lineEnd'] ?? null;

        return $citation['path']
            .(($citation['revisionRef'] ?? null) ? " at {$citation['revisionRef']}" : '')
            .(($citation['lineStart'] ?? null) ? " lines {$citation['lineStart']}".($end ? "–{$end}" : '') : '');
    }
}
