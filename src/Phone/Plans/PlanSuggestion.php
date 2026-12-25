<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Bullets;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class PlanSuggestion
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.plan-suggestion';

    public array $body;

    public function __construct(
        array $suggestion,
        array $answers = [],
        public ?string $ref = null,
    ) {
        $this->body = [
            new Line('Jev suggestion', 'HEADING'),
            new Line('Status: '.($suggestion['status'] ?? 'Unavailable')),
            ...(($suggestion['reason'] ?? '') === '' ? [] : [new Line($suggestion['reason'])]),
            ...(($suggestion['answers_at_evaluation'] ?? []) === $answers ? [] : [new Line('Your answers have changed since this suggestion.')]),
            ...(($suggestion['status'] ?? '') !== 'evaluated' ? [] : [
                ...(($suggestion['question'] ?? '') === '' ? [] : [new Line($suggestion['question'])]),
                new Line('Confidence: '.($suggestion['confidence'] ?? 'Not provided')),
                new Bullets(array_map(fn (array $source) => [
                    new Line($source['title'], 'LINK', Press::open($source['url'])),
                    new Line("revision {$source['revision']}", 'SMALL'),
                ], $suggestion['sources'] ?? [])),
            ]),
        ];
    }
}
