<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class PlanCreate
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.plan-create';

    public array $body;

    public function __construct(
        string $description = '',
        string $reviewMode = 'guided',
        public ?string $ref = null,
    ) {
        $this->body = [
            new Heading('Plan a project'),
            new Line('Saved plans', 'LINK', Press::open('/molly/plans')),
            new Line('Describe a project or collection of tasks. The optional Tarpit review asks one question at a time before you choose a small task to run.'),
            new Line('Planning saves your answers and shows bundled source references. Saving a plan and answering the guided questions stay local: they do not call a model, change files, or enable Jev. A later explicit suggestion is a separate request and requires the default-off Jev integration (MOLLY_JEV_ENABLED=true) plus Laravel AI provider credentials.'),
            new Field('What would you like to build?', Press::set('description'), $description, 'Describe the result you need and who will use the project. Limit 1500 UTF-8 bytes. Some characters use more than one byte.', lines: 5),
            new ReviewChoice($reviewMode),
            new Button('Save plan', Press::call('store')),
            new Line('Browse the bundled sources and questions', 'LINK', Press::open('/molly/guide')),
        ];
    }
}
