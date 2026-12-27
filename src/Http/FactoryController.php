<?php

namespace Sifrious\Molly\Http;

use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Inertia\Inertia;
use Inertia\Response;
use Sifrious\Molly\Actions\ReadFactory;
use Sifrious\Molly\Factory\FactoryState;

/** The Factory board and the page of one card. Both only read. */
class FactoryController
{
    public function index(Request $request, ReadFactory $factory): Response
    {
        $workspace = $request->query('workspace');
        $show = $request->query('show');
        $board = null;
        $read = function () use ($factory, $workspace, $show, &$board): array {
            return $board ??= $factory->handle(
                is_string($workspace) && $workspace !== '' ? $workspace : null,
                is_string($show) && FactoryState::tryFrom($show) !== null ? $show : null,
            );
        };

        // The page without JavaScript reads the same board in resources/views/factory-baseline.blade.php.
        return Inertia::render('Factory/Index', ['factory' => $read])
            ->withViewData(['baseline' => 'molly::factory-baseline', 'factory' => $read]);
    }

    public function show(string $task, Request $request, ReadFactory $factory): Response|JsonResponse
    {
        $card = $factory->task($task) ?? abort(404);

        if ($request->expectsJson() && ! $request->hasHeader('X-Inertia')) {
            return response()->json($card);
        }

        return Inertia::render('Factory/Show', ['card' => $card])
            ->withViewData(['baseline' => 'molly::factory-task-baseline', 'card' => $card]);
    }
}
