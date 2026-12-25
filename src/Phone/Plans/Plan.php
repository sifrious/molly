<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Facts;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Plan
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.plan';

    public array $body;

    public function __construct(
        string $id,
        string $description,
        string $reviewMode,
        bool $completed,
        string $guideVersion,
        string $workspace,
        bool $canSuggest = false,
        array $answers = [],
        array $suggestion = [],
        array $tasks = [],
        array $steps = [],
        ?array $nextStep = null,
        array $sources = [],
        array $sourceTitles = [],
        array $old = [],
        public ?string $ref = null,
    ) {
        $answered = array_filter($steps, fn (array $step) => array_key_exists($step['id'], $answers));
        $this->body = [
            new Heading('Project plan'),
            new Line('Saved plans', 'LINK', Press::open('/molly/plans')),
            ...($canSuggest ? [
                new Line('Ask for a bounded Jev classification through Laravel AI. Molly sends only this plan, its answers, and bundled source excerpts. The suggestion does not edit your answers, approve a task, or override Pest, Tarpit, retries, or completion.'),
                new Button('Ask for a Tarpit suggestion', Press::call('suggest', $id)),
            ] : [new Line('Jev classification is off or not configured (MOLLY_JEV_ENABLED defaults to false). Guided review works offline with no classification request.')]),
            ...($suggestion === [] ? [] : [new PlanSuggestion($suggestion, $answers)]),
            ...($tasks === [] ? [] : [
                new Line('Tasks from this plan', 'HEADING'),
                new Rows(array_map(fn (array $task) => new Row(new Line($task['id'], 'LINK'), [$task['status']], Press::open("/molly/tasks/{$task['id']}")), $tasks)),
            ]),
            new Facts([
                'Plan ID' => $id,
                'Review' => match (true) {
                    $reviewMode === 'skip' => 'Skipped by choice',
                    $completed => 'Questions complete',
                    default => 'In progress',
                },
                'Guide version' => $guideVersion,
            ]),
            new Line('What you want to build', 'HEADING'),
            new Written($description),
            ...($answers === [] ? [] : [
                new Line('Your answers', 'HEADING'),
                new Facts(array_combine(array_column($answered, 'title'), array_map(fn (array $step) => new Written($answers[$step['id']]), $answered))),
            ]),
            ...($nextStep === null ? [] : [new PlanQuestion($id, $nextStep, $sourceTitles, $old['answer'] ?? '')]),
            new Line('Source references', 'HEADING'),
            new Line('Browse all bundled sources and their connections', 'LINK', Press::open('/molly/guide')),
            new Line('These bundled excerpts offer questions to consider. Your answers define the plan.'),
            ...($sources === []
                ? [new Line('No matching source excerpts.')]
                : array_map(fn (array $source) => new SourceExcerpt($source['id'], $source['title'], $source['url'], $source['revision'], $source['content'], true), $sources)),
            ...($completed ? [new PlanTask($id, $workspace, $old)] : []),
        ];
    }
}
