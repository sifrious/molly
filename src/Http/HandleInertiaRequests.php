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
            'home' => route('molly.tasks.index'),
            'ticketsUrl' => route('molly.tickets.index'),
            'nav' => fn (): array => Navigation::items(),
            'notice' => fn () => $request->session()->get('status'),
        ];
    }
}
