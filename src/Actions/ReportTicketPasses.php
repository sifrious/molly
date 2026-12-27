<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Collection;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Log;
use Sifrious\Molly\Contracts\LifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Models\TicketPass;
use Sifrious\Molly\NeedsYou\HubSettings;
use Throwable;

class ReportTicketPasses
{
    private const BATCH = 20;

    private const ACCEPTED = [200, 201];

    private const REFUSED = [404, 422];

    public function queue(LifecycleEvent $event): void
    {
        if ($event->type() !== LifecycleEventType::VerificationFinished || ! HubSettings::load()->enabled()) {
            return;
        }

        if (Task::whereKey($event->taskId)->whereNotNull('ticket')->exists()) {
            TicketPass::insertOrIgnore(['event_id' => $event->eventId, 'state' => TicketPass::PENDING]);
        }
    }

    public function afterCommit(): void
    {
        try {
            $this->handle();
        } catch (Throwable $exception) {
            Log::warning('Molly could not send ticket passes to the hub: '.$this->withoutToken($exception->getMessage(), HubSettings::load()).' Molly tries again after the next event or with molly:ticket-passes.');
        }
    }

    /** @return array{sent: int, refused: int, kept: int} */
    public function handle(bool $onlyDue = true): array
    {
        $counts = ['sent' => 0, 'refused' => 0, 'kept' => 0];
        $hub = HubSettings::load();
        if (! $hub->enabled()) {
            return $counts;
        }

        foreach ($this->pending($onlyDue) as $pending) {
            if (! $this->claim($pending['pass'])) {
                continue;
            }
            $result = $this->send($hub, ...$pending);
            $counts[$result]++;
            if ($result === 'kept') {
                $this->waitForTheHub();

                break;
            }
        }

        return $counts;
    }

    /** @return Collection<int, array{pass: TicketPass, ticket: string, occurredAt: string}> */
    private function pending(bool $onlyDue): Collection
    {
        $due = now()->subSeconds((int) config('molly.hub.retry_seconds', 300));
        $passes = TicketPass::where('state', TicketPass::PENDING)
            ->when($onlyDue, fn ($query) => $query->where(fn ($query) => $query->whereNull('attempted_at')->orWhere('attempted_at', '<=', $due)))
            ->orderBy('id')
            ->limit(self::BATCH)
            ->get();
        $events = LifecycleEventRow::whereIn('event_id', $passes->pluck('event_id'))->get(['event_id', 'task_id', 'occurred_at'])->keyBy('event_id');
        $tickets = Task::whereIn('id', $events->pluck('task_id'))->pluck('ticket', 'id');

        return $passes
            ->map(function (TicketPass $pass) use ($events, $tickets): ?array {
                $event = $events->get($pass->event_id);
                $ticket = $event === null ? null : $tickets->get($event->task_id);

                return $ticket === null ? null : ['pass' => $pass, 'ticket' => $ticket, 'occurredAt' => $event->occurred_at];
            })
            ->filter()
            ->values()
            ->toBase();
    }

    private function claim(TicketPass $pass): bool
    {
        $seen = $pass->getRawOriginal('attempted_at');

        return TicketPass::whereKey($pass->id)
            ->where('state', TicketPass::PENDING)
            ->where(fn ($query) => $seen === null ? $query->whereNull('attempted_at') : $query->where('attempted_at', $seen))
            ->update(['attempted_at' => now()]) === 1;
    }

    /** @return 'sent'|'refused'|'kept' */
    private function send(HubSettings $hub, TicketPass $pass, string $ticket, string $occurredAt): string
    {
        $timeout = (int) config('molly.hub.timeout', 3);

        try {
            $status = Http::withToken((string) $hub->token)
                ->acceptJson()
                ->connectTimeout($timeout)
                ->timeout($timeout)
                ->post($hub->endpoint('/api/v1/ticket-passes'), [
                    'event_id' => $pass->event_id,
                    'ticket_id' => $ticket,
                    'occurred_at' => $occurredAt,
                ])
                ->status();
        } catch (Throwable $exception) {
            return $this->keep($pass, $ticket, 'no answer ('.$this->withoutToken($exception->getMessage(), $hub).')');
        }

        if (in_array($status, self::ACCEPTED, true)) {
            $this->settle($pass, TicketPass::SENT, 'HTTP '.$status);

            return 'sent';
        }

        if (in_array($status, self::REFUSED, true)) {
            $this->settle($pass, TicketPass::REFUSED, 'HTTP '.$status);
            Log::warning('The hub refused the pass of '.$ticket.' (event '.$pass->event_id.') with HTTP '.$status.'. Molly will not send it again.');

            return 'refused';
        }

        return $this->keep($pass, $ticket, 'HTTP '.$status);
    }

    private function keep(TicketPass $pass, string $ticket, string $answer): string
    {
        $answer = mb_strimwidth($answer, 0, 255);
        TicketPass::whereKey($pass->id)->update(['answer' => $answer]);
        Log::warning('The hub did not take the pass of '.$ticket.' (event '.$pass->event_id.'): '.$answer.'. Molly tries again later.');

        return 'kept';
    }

    private function waitForTheHub(): void
    {
        TicketPass::where('state', TicketPass::PENDING)->update(['attempted_at' => now()]);
    }

    private function settle(TicketPass $pass, string $state, string $answer): void
    {
        TicketPass::whereKey($pass->id)->update(['state' => $state, 'answer' => $answer]);
    }

    private function withoutToken(string $message, HubSettings $hub): string
    {
        return $hub->token === null ? $message : str_replace($hub->token, '[token]', $message);
    }
}
