<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class TaskLane
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.task-lane';

    public array $body;

    /** @param array<string, list<array<string, mixed>>> $columns The cards of the lane, by the name of their column. */
    public function __construct(
        array $task,
        int $attempts,
        array $columns = [],
        array $edges = [],
        public ?string $ref = null,
    ) {
        $status = $task['metadata']['status'] ?? null;
        $this->body = [new Notice([
            new Line($task['label'], 'LINK', Press::open("/molly/tasks/{$task['key']}")),
            new Wrap([new Chip(ucfirst($status ?? 'Not recorded'), $status ?? 'pending'), new Line($attempts.($attempts === 1 ? ' attempt' : ' attempts'), 'MUTED')]),
            ...array_map(fn (string $name, array $cards) => new Rows(array_map(
                fn (array $card) => self::card($card, self::leads($card, $columns, $edges)),
                $cards,
            ), $name), array_keys($columns), $columns),
        ])];
    }

    private static function card(array $card, array $leads): Row
    {
        $node = $card['node'];
        [$title, $detail] = self::words($card);
        $result = in_array($node['type'], ['run', 'verifier_evidence'], true);

        return new Row(
            new Line($title, 'STRONG'),
            [$result || $node['type'] === 'blocker' ? new Chip($detail, self::state($node)) : $detail],
            $node['type'] === 'run' ? Press::open("/molly/runs/{$node['key']}") : null,
            more: array_map(fn (string $lead) => new Line($lead, 'SMALL'), $leads),
        );
    }

    /** @return array{string, string} */
    private static function words(array $card): array
    {
        $node = $card['node'];

        return match ($node['type']) {
            'run' => ['Attempt '.($card['row'] + 1), ucfirst($node['metadata']['status'] ?? 'Not recorded')],
            'verifier_evidence' => [$node['label'], $node['metadata']['state'] ?? 'Not recorded'],
            'blocker' => ['Blocked by '.($node['metadata']['verifier'] ?? 'a check'), $node['label']],
            default => [ProjectGraph::TYPES[$node['type']] ?? $node['type'], $node['label']],
        };
    }

    private static function state(array $node): string
    {
        $status = $node['metadata']['status'] ?? null;
        $state = $node['metadata']['state'] ?? null;

        return match (true) {
            $node['type'] === 'blocker', in_array($status, ['failed', 'stopped'], true), $state === 'FAIL' => 'blocked',
            $status === 'running' => 'in_progress',
            $status === 'completed', $state === 'PASS' => 'ready',
            $node['type'] === 'verifier_evidence' => 'unchecked',
            default => 'waiting',
        };
    }

    /** @return list<string> */
    private static function leads(array $card, array $columns, array $edges): array
    {
        $cards = array_merge(...array_values($columns));
        $byId = array_combine(array_map(fn (array $other) => $other['node']['id'], $cards), $cards);
        $checks = [];
        foreach ($cards as $other) {
            if ($other['node']['type'] === 'verifier_evidence') {
                $checks[$other['node']['key']] = $other['node']['id'];
            }
        }
        $leads = [];
        foreach ($edges as $edge) {
            $to = $byId[$edge['to']] ?? null;
            $from = $byId[$edge['relation'] === 'blocked_by' ? $checks[$to['node']['key'] ?? ''] ?? $edge['from'] : $edge['from']] ?? null;
            if ($from === null || $to === null || $from['column'] === $to['column']) {
                continue;
            }
            if (! in_array($edge['relation'], ['blocked_by', 'changes'], true) && $from['column'] > $to['column']) {
                [$from, $to] = [$to, $from];
            }
            if ($from['node']['id'] !== $card['node']['id']) {
                continue;
            }
            [$title, $detail] = self::words($to);
            $leads[] = match ($edge['relation']) {
                'blocked_by' => "blocked by {$detail}",
                'changes' => "changes a file: {$detail}",
                default => 'leads to '.(in_array($to['node']['type'], ['run', 'verifier_evidence'], true) ? $title : "{$title}: {$detail}"),
            };
        }

        return $leads;
    }
}
