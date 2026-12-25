<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Plans
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.plans';

    public array $body;

    public function __construct(array $plans, public ?string $ref = null)
    {
        $this->body = [
            new Heading('Saved plans'),
            new Line('Plan a project', 'LINK', Press::open('/molly/plans/create')),
            new Line('The 20 most recent plans. Open a plan to continue its Tarpit review or choose another task.'),
            new Rows(array_map(fn (array $plan) => new Row(
                new Line($plan['description'], 'STRONG'),
                [match (true) {
                    $plan['review_mode'] === 'skip' => 'Review skipped by choice',
                    $plan['completed'] => 'Questions complete',
                    default => 'Review in progress',
                }],
                Press::open("/molly/plans/{$plan['id']}"),
            ), $plans), empty: 'No saved plans yet.'),
        ];
    }
}
