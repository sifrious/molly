<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Tickets\LinearSnapshot;
use Sifrious\Molly\Tickets\TicketGraph;

class ReadTicketGraph
{
    /**
     * @return array<string, mixed> the graph that TicketGraph::from() makes
     */
    public function handle(string $snapshotPath, string $curatedPath): array
    {
        $snapshot = LinearSnapshot::read($snapshotPath);
        $curated = LinearSnapshot::read($curatedPath);
        // Names the file when it holds no issues.
        LinearSnapshot::issues($snapshot, $snapshotPath);

        return TicketGraph::from($snapshot, $curated);
    }
}
