<?php

namespace Sifrious\Molly\Http;

use Sifrious\Molly\Actions\ReadNeedsYou;
use Sifrious\Molly\Tickets\LinearSnapshot;

/** The main navigation, the same on the Blade pages and the React pages. */
class Navigation
{
    /**
     * The ticket pages are listed once this machine has a Linear file for one of them.
     *
     * @return list<array{label: string, href: string, count?: int}>
     */
    public static function items(): array
    {
        $tickets = is_file(LinearSnapshot::projectPath()) || is_file((string) config('molly.tickets.snapshot')) ? [
            'Upcoming' => 'molly.tickets.upcoming',
            'Tickets' => 'molly.tickets.index',
            'Milestones' => 'molly.tickets.milestones',
        ] : [];

        $routes = [
            'Needs you' => 'molly.needs-you',
            ...$tickets,
            'Tasks' => 'molly.tasks.index',
            'Factory' => 'molly.factory',
            'Project graph' => 'molly.graph',
            'Loop Studio' => 'molly.loop.index',
            'Status' => 'molly.status',
            'Readiness' => 'molly.readiness',
            'Plans' => 'molly.plans.index',
            'Change impact' => 'molly.change-impact',
            'Learn' => 'molly.learning-paths.index',
            'Phone components' => 'molly.phone-components',
            'Screens' => 'molly.screens.index',
        ];

        return array_map(
            fn (string $label, string $route): array => [
                'label' => $label,
                'href' => route($route),
                ...($route === 'molly.needs-you' ? ['count' => app(ReadNeedsYou::class)->count()] : []),
            ],
            array_keys($routes),
            $routes,
        );
    }
}
