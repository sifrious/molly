<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class LearningPaths
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.learning-paths';

    public array $body;

    public function __construct(array $templates, public ?string $ref = null)
    {
        $this->body = [
            new Heading('Learning paths', lede: "Goal-oriented walks over Molly's knowledge and project graphs. Each path follows graph relationships from a starting concept through connected nodes. Gaps are reported when connectivity is missing."),
            $templates === []
                ? new Notice('No path templates are available. Index a knowledge graph first with php artisan molly:knowledge:index laravel.')
                : new Rows(array_map(fn (array $template) => new Row(
                    new Line($template['title'], 'STRONG'),
                    ['Namespace' => new Line($template['namespace'], 'MONO'), 'Description' => $template['description']],
                    more: new Line('Walk path', 'LINK', Press::open("/molly/learn/{$template['id']}")),
                ), $templates), 'Available path templates'),
        ];
    }
}
