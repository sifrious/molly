<?php

namespace Sifrious\Molly\Http;

use Illuminate\Contracts\View\View;
use Inertia\Inertia;
use Inertia\Response;
use Sifrious\Molly\Actions\CheckHealth;
use Sifrious\Molly\Actions\ReadWork;

class StatusController
{
    /** The latest runs whose events the page lists. */
    private const RUNS = 25;

    /** The status bar on its own, which every page asks for again while it is open. */
    public function bar(): View
    {
        return view('molly::status-bar-details');
    }

    public function show(ReadWork $work, CheckHealth $health): Response
    {
        return Inertia::render('Status', [
            'work' => fn (): array => $work->handle(self::RUNS),
            'health' => Inertia::defer(fn (): array => $health->handle(base_path())),
            'readinessUrl' => route('molly.readiness'),
        ]);
    }
}
