<?php

namespace Sifrious\Molly\Phone\Runs;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Connections
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.runs.connections';

    public Stack $content;

    /** @param  array<string, mixed>  $connections  what FindTaskConnections returns */
    public function __construct(string $taskId, string $task, array $connections, ?string $thread = null)
    {
        $this->content = new Stack([
            new Line('Back to '.$task, 'LINK', Press::open('/molly/tasks/'.$taskId)),
            new Heading('Connections for '.$task, lede: 'Link an Amp thread to keep a record of where you worked on this task. Moving the thread to another task keeps the earlier association.'),
            new Field('Amp thread ID', Press::set('thread'), $thread, 'Copy the ID from an Amp thread URL. Saving a link does not start work or verify a connection.', placeholder: 'T-00000000-0000-0000-0000-000000000000'),
            new Button('Link thread', Press::call('link', $taskId)),
            new Line('Task association history', 'HEADING'),
            $connections['reason'] ?? 'Amp connection status observed.',
            $connections['observed_at'] ? 'Checked at '.$connections['observed_at'].' using Amp '.($connections['provider_version'] ?? 'with an unknown version').'.' : null,
            $connections['matches'] === [] ? 'No linked threads yet.' : [
                new Button('Check connections', Press::call('refresh', $taskId)),
                new Rows(array_map(self::row(...), $connections['matches']), 'Amp threads linked to this task'),
            ],
            $connections['truncated'] ? 'Showing the 20 most recently linked threads.' : null,
            'Task links come from your saved associations. Amp reports whether an executor is connected and working. Those facts do not verify an Orb identity, prove the executor is working on this Molly task, or permit Molly to send work.',
        ]);
    }

    private static function row(array $match): Row
    {
        return new Row(new Line($match['thread_id'], 'LINK'), [
            'Connection' => [ucfirst($match['connection']), $match['working'] === null ? null : ($match['working'] ? 'Working' : 'Not working')],
            'Task association' => $match['association'] === 'latest_recorded' ? 'Latest recorded task' : [
                'Prior task. Latest link is:',
                new Line($match['latest_task']['reference'], 'LINK', Press::open('/molly/tasks/'.$match['latest_task']['id'])),
            ],
            'Linked at' => $match['linked_at'],
        ], Press::open($match['url']));
    }
}
