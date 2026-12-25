<?php

namespace Sifrious\Molly\Phone\Tickets;

final class TicketWords
{
    public const string NONE = '—';

    public const array PRIORITIES = ['No priority', 'Urgent', 'High', 'Medium', 'Low'];

    public static function short(array $ticket): string
    {
        return $ticket['slice'] ?: $ticket['key'];
    }

    public static function long(string $key, array $byKey): string
    {
        return trim($key.' '.($byKey[$key]['slice'] ?? ''));
    }

    public static function fetchedOn(string $fetchedAt): string
    {
        return $fetchedAt === '' ? 'unknown date' : substr($fetchedAt, 0, 10);
    }

    public static function waitingOn(array $ticket, array $byKey): string
    {
        $name = fn (string $key) => isset($byKey[$key]) ? self::short($byKey[$key]) : $key;
        $offMap = count($ticket['offMapBlockers']);
        $parts = [...array_map($name, $ticket['openBlockers']), ...($offMap > 0 ? ["{$offMap} off the map"] : [])];

        return implode(', ', $parts ?: array_map(fn (string $key) => $name($key).' (order)', $ticket['openAfter']));
    }

    public static function explain(array $ticket, array $byKey): string
    {
        $list = fn (array $keys) => implode(', ', array_map(fn (string $key) => isset($byKey[$key]) ? "{$key} ({$byKey[$key]['status']})" : $key, $keys));

        return match ($ticket['state']) {
            'done' => 'Done in Linear.',
            'in_progress' => "{$ticket['status']} in Linear.",
            'blocked' => implode(' ', array_filter([
                $ticket['openBlockers'] === [] ? '' : "Linear says it is blocked by {$list($ticket['openBlockers'])}.",
                $ticket['offMapBlockers'] === [] ? '' : 'Also blocked by '.implode(', ', $ticket['offMapBlockers']).', which are not on this map.',
            ])),
            'waiting' => "Nothing in Linear blocks it, but the curated order puts it after {$list($ticket['openAfter'])}.",
            default => 'Nothing open blocks it and the curated order is satisfied. It can start.',
        };
    }

    public static function nextStep(array $ticket, array $byKey): string
    {
        $first = implode(', ', array_map(fn (string $key) => self::long($key, $byKey), [...$ticket['openBlockers'], ...$ticket['openAfter']]));

        return match ($ticket['state']) {
            'ready' => 'Start it. Nothing open stands before it.',
            'in_progress' => 'Finish the work underway, then the tickets after it can move.',
            'done' => 'Nothing left here.',
            default => 'Finish '.($first ?: 'the blockers off the map').' first.',
        };
    }
}
