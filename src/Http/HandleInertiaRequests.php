<?php

namespace Sifrious\Molly\Http;

use Illuminate\Http\Request;
use Inertia\Middleware;

class HandleInertiaRequests extends Middleware
{
    protected $rootView = 'molly::inertia';

    public function __construct(private readonly UiAssets $assets) {}

    public function version(Request $request): ?string
    {
        return $this->assets->version();
    }

    public function share(Request $request): array
    {
        return [
            ...parent::share($request),
            'ticketsUrl' => route('molly.tickets.index'),
            'nav' => [
                ['label' => 'Upcoming', 'href' => route('molly.tickets.upcoming')],
                ['label' => 'Tickets', 'href' => route('molly.tickets.index')],
                ['label' => 'Milestones', 'href' => route('molly.tickets.milestones')],
                ['label' => 'Tasks', 'href' => route('molly.tasks.index')],
                ['label' => 'Project graph', 'href' => route('molly.graph')],
                ['label' => 'Status', 'href' => route('molly.status')],
                ['label' => 'Readiness', 'href' => route('molly.readiness')],
            ],
        ];
    }
}
