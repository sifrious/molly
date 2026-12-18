<?php

namespace Sifrious\Molly\Http;

use Illuminate\Contracts\View\View;
use Inertia\Inertia;
use Inertia\Response;
use Sifrious\Molly\Actions\CheckHealth;
use Sifrious\Molly\Actions\ReadWork;
use Sifrious\Molly\Actions\ReadWriters;

class StatusController
{
    /** The latest runs whose events the page lists. */
    private const RUNS = 25;

    /** The status bar on its own, which every page asks for again while it is open. */
    public function bar(): View
    {
        return view('molly::status-bar-details');
    }

    public function show(ReadWork $work, ReadWriters $writers, CheckHealth $health): Response
    {
        return Inertia::render('Status', [
            'work' => fn (): array => $work->handle(self::RUNS),
            'writers' => fn (): array => $writers->handle(),
            'health' => Inertia::defer(fn (): array => $health->handle(base_path())),
            'needsYouUrl' => route('molly.needs-you'),
            'readinessUrl' => route('molly.readiness'),
        ]);
    }
}
