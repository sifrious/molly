<?php

namespace Sifrious\Molly\Phone\Runs;

use Illuminate\Support\Str;
use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Base\WriterName;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Tasks
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.runs.tasks';

    private const array STATES = ['pending' => 'Pending', 'running' => 'Running', 'completed' => 'Completed', 'failed' => 'Failed', 'stopped' => 'Stopped'];

    public Stack $content;

    /**
     * @param  array<string, int>  $counts  how many tasks have each status
     * @param  list<array{id: string, nickname: string|null, prompt: string, status: string, writer: array{name: string, kind: string, label: string, detail: string, orb: string|null}, attempts: int, created_at: string, created: string}>  $tasks
     */
    public function __construct(array $counts, array $tasks = [], ?string $status = null, bool $plannedInLinear = false)
    {
        $total = array_sum($counts);

        $this->content = new Stack([
            new Heading('What you asked for.', $total.' saved '.($total === 1 ? 'task' : 'tasks'), 'A task is one small change with a required Pest test. Save a prompt and the files Molly may change, then start a run. The latest 100 tasks are listed.'),
            new Button('Create task', Press::open('/molly/tasks/create')),
            $total === 0 ? self::none($plannedInLinear) : [
                new Wrap(array_map(fn (string $id, string $label) => new Button(
                    ($counts[$id] ?? 0).' '.$label,
                    Press::open($status === $id ? '/molly' : '/molly?status='.$id),
                    ghost: $status !== $id,
                ), array_keys(self::STATES), self::STATES)),
                new Line(($status === null ? 'All tasks' : self::STATES[$status]).' ('.count($tasks).')', 'HEADING'),
                $status === null ? null : new Line('Show all', 'LINK', Press::open('/molly')),
                new Rows(array_map(self::row(...), $tasks), empty: 'No task has this status.'),
            ],
        ]);
    }

    private static function none(bool $plannedInLinear): Plate
    {
        return new Plate('No tasks yet', [
            'Create a task to get started. It is saved in this application and does not run until you start it.',
            "The loop's own runs are not saved tasks. They are on Status.",
            new Line('Status', 'LINK', Press::open('/molly/status')),
            $plannedInLinear ? ['The work planned in Linear is on Upcoming.', new Line('Upcoming', 'LINK', Press::open('/molly/tickets/upcoming'))] : null,
        ]);
    }

    private static function row(array $task): Row
    {
        $prompt = Str::limit($task['prompt'], 100);
        $writer = $task['writer'];

        return new Row(
            [new Line($task['nickname'] ?? $prompt, 'STRONG'), $task['nickname'] === null ? null : new Line($prompt, 'SOFT'), new Line($task['id'], 'SMALL')],
            [
                'Status' => new Wrap(new Chip(self::STATES[$task['status']] ?? $task['status'], $task['status'] === 'running' ? 'working' : $task['status'])),
                'Written by' => new WriterName($writer['kind'], $writer['label'], $writer['name'], $writer['detail'], $writer['orb']),
                'Attempts' => $task['attempts'] ?: 'None',
                'Created' => [$task['created'], new Line($task['created_at'], 'SMALL')],
            ],
            Press::open('/molly/tasks/'.$task['id']),
        );
    }
}
