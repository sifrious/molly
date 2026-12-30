<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Str;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;

/**
 * A saved task in the nine lines that Molly, Merry and a Linear ticket share, always in this order:
 * key, title, text, state with what it needs, ticket, project, files, checks and links. The shape is
 * contracts/wave0/schemas/task.schema.json. It is a copy for reading, and nothing is saved in it.
 */
class DescribeSharedTask
{
    public const SCHEMA = 'task.v1';

    private const TITLE = 200;

    private const TEXT = 20000;

    private const LINKS = 100;

    public function __construct(private InspectTask $inspect) {}

    /** @return array<string, mixed> */
    public function handle(Task $task): array
    {
        $inspection = $this->inspect->handle($task);
        [$state, $needs] = self::state(DisplayStatus::from($inspection['display_status']));
        $text = $task->redactedPrompt();

        return [
            'schema' => self::SCHEMA,
            'key' => 'molly:'.$task->id,
            'title' => $task->nickname ?? (Str::limit(trim((string) preg_replace('/[\x00-\x20\x7f]+/', ' ', $text)), self::TITLE) ?: 'Unnamed task'),
            'text' => mb_substr($text, 0, self::TEXT),
            'state' => $state,
            'needs' => $needs,
            'ticket' => $task->ticket,
            'project' => self::project($task),
            'files' => array_values(array_unique($task->paths ?? [])),
            'checks' => array_values(array_filter([$task->test_path])),
            'links' => [
                ...($inspection['linked_pr'] === null ? [] : ['request:'.$inspection['linked_pr']['url']]),
                ...$task->runs->reverse()->take(self::LINKS - 1)->map(fn (Run $run): string => 'molly_run:'.$run->id)->values()->all(),
            ],
        ];
    }

    /**
     * The shared state of a display status, and what a person has to do when it waits for one.
     * contracts/wave0/task-states.json holds the same table for Merry, which reads Molly's database.
     *
     * @return array{0: string, 1: string|null}
     */
    public static function state(DisplayStatus $status): array
    {
        return match ($status) {
            DisplayStatus::Pending => ['open', null],
            DisplayStatus::Preparing, DisplayStatus::Running, DisplayStatus::HandedOff => ['working', null],
            DisplayStatus::AwaitingApproval => ['needs_you', 'approve change'],
            DisplayStatus::Approved => ['approved', null],
            DisplayStatus::Failed => ['failed', null],
            DisplayStatus::Stopped => ['stopped', null],
            DisplayStatus::Merged => ['done', null],
        };
    }

    /** The GitHub repository as owner/name, else the name of the workspace folder. */
    private static function project(Task $task): ?string
    {
        $name = '[A-Za-z0-9][A-Za-z0-9._-]{0,99}';
        if (preg_match('~\Agithub:('.$name.'/'.$name.')\z~', (string) $task->repository_remote_identity, $match) === 1) {
            return $match[1];
        }
        $folder = basename((string) $task->workspace);

        return preg_match('~\A'.$name.'\z~', $folder) === 1 ? $folder : null;
    }
}
