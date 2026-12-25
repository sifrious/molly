<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Bullets;
use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class PlanQuestion
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.plan-question';

    public array $body;

    public function __construct(
        string $plan,
        array $step,
        array $sourceTitles,
        string $answer = '',
        public ?string $ref = null,
    ) {
        $this->body = [
            new Line($step['title'], 'HEADING'),
            new Line($step['question'], 'STRONG'),
            new Field('Your answer', Press::set('answer'), $answer, "{$step['help']} Limit 600 UTF-8 bytes.", lines: 4),
            new Button('Save answer and continue', Press::call('answer', $plan, $step['id'])),
            new Line('Each answer is saved. You can return to this plan later.'),
            new Line('Sources for this question:'),
            new Bullets(array_map(fn (string $source) => new Line($sourceTitles[$source], 'LINK', Press::open("/molly/guide#source:{$source}")), $step['source_ids'])),
        ];
    }
}
