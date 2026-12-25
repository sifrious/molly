<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class ReviewChoice
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.review-choice';

    public array $options;

    public string $change;

    public function __construct(
        public string $value = 'guided',
        public ?string $ref = null,
    ) {
        $this->options = ['guided' => 'Yes, work through the questions', 'skip' => 'Skip the review and choose a task'];
        $this->change = Press::set('review_mode');
    }
}
