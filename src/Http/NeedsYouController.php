<?php

namespace Sifrious\Molly\Http;

use Illuminate\Http\JsonResponse;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;
use Illuminate\Validation\ValidationException;
use Inertia\Inertia;
use Inertia\Response;
use RuntimeException;
use Sifrious\Molly\Actions\AnswerPlan;
use Sifrious\Molly\Actions\ApproveReviewCandidates;
use Sifrious\Molly\Actions\ApproveTask;
use Sifrious\Molly\Actions\LockProtectedTest;
use Sifrious\Molly\Actions\QueueTask;
use Sifrious\Molly\Actions\ReadNeedsYou;
use Sifrious\Molly\Actions\ShowNeedsYouItem;
use Sifrious\Molly\NeedsYou\Decisions;

class NeedsYouController
{
    private const SAID = ['accepted' => 'accepted', 'rejected' => 'rejected', 'set_aside' => 'set aside', 'reopened' => 'back in the inbox'];

    public function __construct(private ReadNeedsYou $needs) {}

    public function index(): Response
    {
        return Inertia::render('NeedsYou/Index', [
            'inbox' => fn (): array => $this->needs->handle(),
            'decideUrl' => route('molly.needs-you.decide'),
        ]);
    }

    public function show(string $kind, string $id, ShowNeedsYouItem $show): Response
    {
        $item = $this->item($kind, $id);
        $open = $this->open($item['group']);
        $place = array_search($item['key'], array_column($open, 'key'), true);

        return Inertia::render('NeedsYou/Show', [
            'item' => $item,
            'evidence' => $show->handle($item),
            'place' => $place === false ? null : $place + 1,
            'of' => count($open),
            'previous' => $place === false ? null : ($open[$place - 1]['url'] ?? null),
            'next' => $place === false ? null : ($open[$place + 1]['url'] ?? null),
            'inboxUrl' => route('molly.needs-you'),
            'decideUrl' => route('molly.needs-you.decide'),
        ]);
    }

    /** Save a decision about one or more items. It changes no task, run or ticket. */
    public function decide(Request $request, Decisions $decisions): RedirectResponse
    {
        $items = collect($this->needs->handle()['items'])->keyBy('key');
        $data = $request->validate([
            'items' => ['required', 'array', 'max:500'],
            'items.*' => ['required', 'string', Rule::in($items->keys())],
            'choice' => ['required', Rule::in(Decisions::CHOICES)],
            'note' => ['nullable', 'string', 'max:2000', 'required_if:choice,rejected'],
        ], [
            'items.*.in' => 'This item changed since the page was loaded. Reload the inbox.',
            'note.required_if' => 'Say what is wrong with the change.',
        ]);

        $first = $items[$data['items'][0]];
        $next = count($data['items']) === 1 && $data['choice'] !== 'reopened' ? $this->after($first) : route('molly.needs-you');
        $this->orFail(fn () => $decisions->record($data['items'], $data['choice'], $data['note'] ?? null));

        $what = count($data['items']) === 1 ? '"'.$first['title'].'" is ' : count($data['items']).' items are ';

        return redirect($next)->with('status', $what.self::SAID[$data['choice']].'.');
    }

    /**
     * Approve the review candidates a person chose on the Factory board. Each one is read again and
     * answered on its own: accepted, already accepted, stale or refused. The request ID comes back
     * with the answer, so a page that sends the same request again can tell the answers apart.
     */
    public function approve(Request $request, ApproveReviewCandidates $approve): JsonResponse
    {
        $data = $request->validate([
            'request' => ['required', 'string', 'regex:/\A[A-Za-z0-9-]{8,64}\z/'],
            'items' => ['required', 'array', 'min:1', 'max:'.ApproveReviewCandidates::ITEMS],
            'items.*.candidate' => ['required', 'string', 'max:300', 'distinct', 'regex:/\A(task|run):[^\/\\\\]+\z/'],
            'items.*.run' => ['required', 'string', 'max:300'],
            'items.*.digest' => ['required', 'string', 'regex:/\A[0-9a-f]{64}\z/'],
            'items.*.workspace' => ['required', 'string', 'max:4096'],
        ]);
        $items = array_map(fn (array $item): array => array_intersect_key($item, array_flip(['candidate', 'run', 'digest', 'workspace'])), array_values($data['items']));

        return response()->json(['request' => $data['request'], 'results' => $approve->handle($items)])->header('Cache-Control', 'no-store');
    }

    /** Do what the item waits for: approve, lock or retry a task, or answer a plan. */
    public function resolve(string $kind, string $id, Request $request, ApproveTask $approve, LockProtectedTest $lock, QueueTask $queue, AnswerPlan $answer, Decisions $decisions): RedirectResponse
    {
        $item = $this->item($kind, $id);
        $next = $this->after($item);

        if ($kind === 'plan') {
            $data = $request->validate(['step' => ['required', 'string', 'max:128'], 'answer' => ['required', 'string', 'max:600']]);
            $plan = $this->orFail(fn () => $answer->handle($id, $data['step'], $data['answer']));

            return redirect($plan->nextStep() === null ? $next : $item['url'])->with('status', 'Answer saved.');
        }

        $data = $request->validate(['action' => ['required', 'in:approve,lock,retry'], 'files' => ['nullable', 'string', 'max:32768']]);
        $status = match ($data['action']) {
            'approve' => $this->orFail(function () use ($approve, $id): string {
                $approve->handle($id, true);

                return 'Approved. You can open the pull request now.';
            }),
            'lock' => $this->orFail(function () use ($lock, $id, $data): string {
                // Molly runs the test once before locking it, which can take longer than a page may.
                set_time_limit(0);
                $lock->handle($id, true, array_values(array_filter(array_map(trim(...), preg_split('/\R/', $data['files'] ?? '') ?: []))));

                return 'Test locked. Start the task to write the implementation.';
            }),
            'retry' => $this->orFail(function () use ($queue, $id, $decisions, $item): string {
                $queue->handle($id, true);
                // The task stays failed until a worker takes it. If the new attempt fails, it is a new item.
                $decisions->record([$item['key']], 'set_aside', 'Retry requested.');

                return 'Retry requested. The queue worker starts it.';
            }),
        };

        return redirect($data['action'] === 'lock' ? route('molly.tasks.show', $id) : $next)->with('status', $status);
    }

    /** @return array<string, mixed> */
    private function item(string $kind, string $id): array
    {
        return $this->needs->find($kind, $id) ?? abort(404);
    }

    /** @return list<array<string, mixed>> */
    private function open(string $group): array
    {
        return array_values(array_filter($this->needs->handle()['items'], fn (array $item): bool => $item['decision'] === null && $item['group'] === $group));
    }

    /**
     * The next open item of the same group, so a group can be reviewed without going back to the list.
     *
     * @param  array<string, mixed>  $item
     */
    private function after(array $item): string
    {
        $open = $this->open($item['group']);
        $place = array_search($item['key'], array_column($open, 'key'), true);
        $next = $place === false ? null : ($open[$place + 1] ?? $open[$place - 1] ?? null);

        return $next['url'] ?? route('molly.needs-you');
    }

    /**
     * @template T
     *
     * @param  callable(): T  $action
     * @return T
     */
    private function orFail(callable $action): mixed
    {
        try {
            return $action();
        } catch (RuntimeException $exception) {
            throw ValidationException::withMessages(['action' => $exception->getMessage()]);
        }
    }
}
