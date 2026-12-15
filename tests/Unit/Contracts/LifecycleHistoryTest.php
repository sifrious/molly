<?php

use Sifrious\Molly\Contracts\LifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Contracts\LifecycleLog;

/*
 * A workspace has its history twice: the recorded events, and the lines of .molly/lifecycle.jsonl,
 * which can have more of them, or others.
 */

/** @param  array<string, mixed>  $payload */
function historyEvent(LifecycleEventType $type, int $number, array $payload = []): LifecycleEvent
{
    return LifecycleEvent::make($type, sprintf('aaaaaaaa-aaaa-4aaa-8aaa-%012d', $number), new DateTimeImmutable('2026-12-14T10:00:00Z'), 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb', null, $payload);
}

/**
 * @param  list<LifecycleEvent|string>  $lines  of the file
 * @param  list<LifecycleEvent>  $recorded
 * @return list<string> the events of the history as lines
 */
function historyOf(array $lines, array $recorded): array
{
    $text = implode("\n", array_map(fn (LifecycleEvent|string $line): string => is_string($line) ? $line : $line->toJson(), $lines))."\n";

    return array_map(fn (LifecycleEvent $event): string => $event->toJson(), LifecycleLog::history($text, $recorded)->events());
}

/** @return list<string> */
function asLines(LifecycleEvent ...$events): array
{
    return array_map(fn (LifecycleEvent $event): string => $event->toJson(), $events);
}

it('shows the events that only the file holds, and then the recorded ones in their order', function (): void {
    [$created, $started, $failed] = [historyEvent(LifecycleEventType::Created, 1), historyEvent(LifecycleEventType::AgentStarted, 2), historyEvent(LifecycleEventType::Failed, 3)];
    [$old, $older] = [historyEvent(LifecycleEventType::HandedOff, 4), historyEvent(LifecycleEventType::Recovered, 5)];
    $lines = [$failed, $older, 'not json', $started, $old, $older];

    expect(historyOf($lines, [$created, $started, $failed]))->toBe(asLines($older, $old, $created, $started, $failed))
        ->and(historyOf($lines, []))->toBe(asLines($failed, $older, $started, $old))
        ->and(historyOf([], [$created]))->toBe(asLines($created))
        ->and(historyOf([], []))->toBe([]);
});

it('shows a recorded event as it was recorded when its line was changed', function (): void {
    [$created, $started] = [historyEvent(LifecycleEventType::Created, 1), historyEvent(LifecycleEventType::AgentStarted, 2)];
    $lines = [historyEvent(LifecycleEventType::ApprovalResolved, 1), historyEvent(LifecycleEventType::AgentStarted, 2, ['note' => 'changed'])];

    expect(historyOf($lines, [$created, $started]))->toBe(asLines($created, $started));
});
