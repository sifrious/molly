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
        [$workspace, $show] = $this->scope($request);
        $board = null;
        $read = function () use ($factory, $workspace, $show, &$board): array {
            return $board ??= $factory->handle($workspace, $show);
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

    /** The board for a page that is open: a new snapshot, or what changed since the cursor it sends. */
    public function live(Request $request, ReadFactory $factory): JsonResponse
    {
        [$workspace, $show] = $this->scope($request);
        $held = $request->query('held');

        return $this->fresh($factory->changes($workspace, $show, $this->cursor($request), is_string($held) && $held !== '' ? explode(',', $held) : []));
    }

    /** One card for its page while the page is open. */
    public function liveTask(string $task, Request $request, ReadFactory $factory): JsonResponse
    {
        return $this->fresh($factory->cardChanges($task, $this->cursor($request)) ?? abort(404));
    }

    /** @return array{0: string|null, 1: string|null} the workspace in scope and the state shown in full */
    private function scope(Request $request): array
    {
        $workspace = $request->query('workspace');
        $show = $request->query('show');

        return [
            is_string($workspace) && $workspace !== '' ? $workspace : null,
            is_string($show) && FactoryState::tryFrom($show) !== null ? $show : null,
        ];
    }

    private function cursor(Request $request): ?string
    {
        $cursor = $request->query('cursor');

        return is_string($cursor) && $cursor !== '' ? $cursor : null;
    }

    /** @param  array<string, mixed>  $answer */
    private function fresh(array $answer): JsonResponse
    {
        // Each answer is for one moment. A cache that kept it would hand an old board to a later request.
        return response()->json($answer)->header('Cache-Control', 'no-store');
    }
}
