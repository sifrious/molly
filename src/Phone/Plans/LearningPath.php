<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Bullets;
use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Facts;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class LearningPath
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.learning-path';

    public array $body;

    public function __construct(
        string $title,
        string $description,
        string $template,
        string $freshness,
        array $steps = [],
        array $gaps = [],
        bool $complete = false,
        ?string $repository = null,
        ?string $revision = null,
        ?string $error = null,
        public ?string $ref = null,
    ) {
        $mono = fn (?string $text) => $text ? new Line($text, 'MONO') : null;
        $this->body = [
            new Heading($title, lede: $description === '' ? null : $description),
            new Facts(array_filter(['Template' => $mono($template), 'Freshness' => $freshness, 'Repository' => $mono($repository), 'Revision' => $mono($revision)])),
            ...($error === null ? [] : [new Notice($error, true)]),
            ...($gaps === [] ? [] : [new Line('Gaps', 'HEADING'), new Bullets($gaps)]),
            ...($steps === [] ? [new Notice('This path has no steps. The seed concept may not exist in the indexed graph.')] : [
                new Line('Steps', 'HEADING'),
                new Bullets(array_map(fn (array $step) => new LearningStep(
                    $step['node'],
                    $step['node_kind'],
                    $step['why'],
                    $step['citations'] ?? [],
                    $step['next_relationship'] ?? null,
                    $step['next_node'] ?? null,
                    $step['exercise'] ?? null,
                ), $steps), true),
            ]),
            ...($complete ? [new Notice('Path complete. All steps connected through graph relationships.')] : []),
            new Button('All paths', Press::open('/molly/learn'), true),
        ];
    }
}
