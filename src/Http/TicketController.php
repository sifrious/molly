<?php

namespace Sifrious\Molly\Http;

use Illuminate\Http\Request;
use Inertia\Inertia;
use Inertia\Response;
use RuntimeException;
use Sifrious\Molly\Actions\ReadTicketGraph;
use Sifrious\Molly\Actions\ReadUpcomingTickets;
use Sifrious\Molly\Tickets\LinearSnapshot;

class TicketController
{
    public function index(Request $request, ReadTicketGraph $read): Response
    {
        return $this->render('Tickets/Index', $read, fn (array $graph): array => [
            'selected' => $this->knownKey($graph, (string) $request->query('ticket', '')) ?? ($graph['critical'][1] ?? $graph['critical'][0] ?? null),
        ]);
    }

    public function upcoming(ReadUpcomingTickets $read): Response
    {
        $path = LinearSnapshot::projectPath();

        try {
            return Inertia::render('Tickets/Upcoming', ['upcoming' => $read->handle($path)]);
        } catch (RuntimeException $exception) {
            return Inertia::render('Tickets/UpcomingUnavailable', ['error' => $exception->getMessage(), 'path' => $path]);
        }
    }

    public function milestones(ReadTicketGraph $read): Response
    {
        return $this->render('Tickets/Milestones', $read);
    }

    public function show(string $key, ReadTicketGraph $read): Response
    {
        return $this->render('Tickets/Show', $read, function (array $graph) use ($key): array {
            abort_if($this->knownKey($graph, $key) === null, 404);

            return ['ticketKey' => $key];
        });
    }

    private function render(string $component, ReadTicketGraph $read, ?callable $extra = null): Response
    {
        $snapshot = (string) config('molly.tickets.snapshot');
        $curated = (string) config('molly.tickets.curated');

        try {
            $graph = $read->handle($snapshot, $curated);
        } catch (RuntimeException $exception) {
            return Inertia::render('Tickets/Unavailable', [
                'error' => $exception->getMessage(),
                'snapshot' => $snapshot,
                'curated' => $curated,
            ]);
        }

        return Inertia::render($component, [
            'graph' => $graph,
            'pullRequestUrl' => (string) config('molly.tickets.pull_request_url'),
            ...($extra === null ? [] : $extra($graph)),
        ]);
    }

    private function knownKey(array $graph, string $key): ?string
    {
        return in_array($key, array_column($graph['tickets'], 'key'), true) ? $key : null;
    }
}
