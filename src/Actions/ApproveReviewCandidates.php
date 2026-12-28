<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Contracts\Cache\LockTimeoutException;
use Illuminate\Support\Facades\Cache;
use RuntimeException;
use Sifrious\Molly\CodedMessage;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Factory\FactoryCard;
use Sifrious\Molly\Factory\FactoryProjector;
use Sifrious\Molly\Factory\FactoryState;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\NeedsYou\Decisions;

/**
 * Approve the review candidates a person chose on the Factory board, each on its own. A candidate
 * is read again when it is decided: it must still wait in the inbox and name the run, the
 * workspace and the digest the person read, and its checks must have passed. Each one is
 * `accepted`, `already_accepted`, `stale` or `refused`, so a stale candidate stays unapproved and
 * never stops the others.
 *
 * The authorities stay where they are: ApproveTask for a saved task, and NeedsYou\Decisions for a
 * molly-core run. An approval commits, pushes, merges and sends nothing. A rejection, a send-back
 * and an answer are not decided here: each has its own page in the inbox.
 */
class ApproveReviewCandidates
{
    /** The candidates one request may name. */
    public const ITEMS = 50;

    public function __construct(
        private ReadFactoryRecords $records,
        private FactoryProjector $projector,
        private ReadNeedsYou $needs,
        private ReadDisplayStatus $status,
        private ApproveTask $approve,
        private Decisions $decisions,
    ) {}

    /**
     * @param  list<array{candidate: string, run: string, digest: string, workspace: string}>  $items
     * @return list<array{candidate: string, title: string|null, outcome: string, code: string|null, message: string, receipt: array<string, mixed>|null}>
     */
    public function handle(array $items): array
    {
        $cards = $this->projector->project($this->records->handle()['records'], now())->cards;
        $byCandidate = [];
        $byWork = [];
        foreach ($cards as $card) {
            if (is_string($card->review['candidate'] ?? null)) {
                $byCandidate[$card->review['candidate']] = $card;
            }
            $byWork[$card->origin === 'task' ? 'task:'.$card->taskId : 'run:'.$card->runId] = $card;
        }
        $open = [];
        foreach ($this->needs->handle()['items'] as $item) {
            if ($item['decision'] === null) {
                $open[$item['key']] = true;
            }
        }

        return array_map(function (array $item) use ($byCandidate, $byWork, $open): array {
            [$kind, $id] = array_pad(explode(':', $item['candidate'], 3), 2, '');
            $card = $byCandidate[$item['candidate']] ?? $byWork[$kind.':'.$id] ?? null;

            try {
                // One decision about a candidate at a time, so a second click waits and finds it decided.
                return Cache::lock('molly:review:'.hash('sha256', $item['candidate']), 30)
                    ->block(10, fn (): array => $this->one($item, $card, isset($open[$item['candidate']])));
            } catch (LockTimeoutException) {
                return self::result($item, $card, 'refused', 'DECISION_BUSY', 'Another decision about this candidate is being recorded. Read the board again.');
            }
        }, $items);
    }

    /** @param  array{candidate: string, run: string, digest: string, workspace: string}  $item */
    private function one(array $item, ?FactoryCard $card, bool $open): array
    {
        $review = $card?->review;
        if ($card === null) {
            return self::result($item, null, 'stale', 'CANDIDATE_REPLACED', 'No card holds this candidate now. Read the board again.');
        }
        if ($card->workspace !== $item['workspace']) {
            return self::result($item, $card, 'refused', 'WORKSPACE_MISMATCH', 'The candidate belongs to '.$card->workspaceLabel.', not to the workspace you approved it in.');
        }
        if (($review['candidate'] ?? null) !== $item['candidate']) {
            return $this->decided($item, $card);
        }
        if ($review['runId'] !== $item['run']) {
            return self::result($item, $card, 'stale', 'CANDIDATE_REPLACED', 'Run '.$review['runId'].' replaced run '.$item['run'].'. Read the new run before you approve it.');
        }
        if ($review['authority'] !== 'web') {
            return self::result($item, $card, 'refused', 'WEB_AUTHORITY_UNAVAILABLE', (string) $review['why']);
        }
        if ($review['digest'] !== $item['digest']) {
            return self::result($item, $card, 'stale', 'DIGEST_CHANGED', 'The change has digest '.substr((string) $review['digest'], 0, 12).' now. You read '.substr($item['digest'], 0, 12).'. Read it again before you approve it.');
        }
        if (! $open) {
            return self::result($item, $card, 'refused', 'NOT_IN_INBOX', 'The inbox does not ask for this decision now. Open the card to see why.');
        }

        return $review['kind'] === 'task' ? $this->approveTask($item, $card) : $this->acceptRun($item, $card);
    }

    /**
     * A candidate that no longer waits: approved before with the same digest, decided another way,
     * or never verified.
     *
     * @param  array{candidate: string, run: string, digest: string, workspace: string}  $item
     */
    private function decided(array $item, FactoryCard $card): array
    {
        if ($card->runId !== $item['run']) {
            return self::result($item, $card, 'stale', 'CANDIDATE_REPLACED', 'Run '.$card->runId.' replaced run '.$item['run'].'. Read the new run before you approve it.');
        }
        if ($card->origin === 'task' && $card->approval === 'approved') {
            return $this->approveTask($item, $card);
        }
        if ($card->origin === 'loop' && ($card->decision['choice'] ?? null) === 'accepted') {
            return self::result($item, $card, 'already_accepted', null, 'Accepted before. Nothing new was recorded.', ['kind' => 'inbox_decision', 'item' => $item['candidate'], 'choice' => 'accepted', 'at' => $card->decision['at']]);
        }
        if (($card->review['authority'] ?? null) === 'terminal') {
            return self::result($item, $card, 'refused', 'WEB_AUTHORITY_UNAVAILABLE', $card->review['why'].' Run: '.$card->review['terminal']);
        }
        if ($card->decision !== null || $card->approval === 'rejected') {
            return self::result($item, $card, 'refused', 'ALREADY_DECIDED', 'A person decided '.str_replace('_', ' ', (string) ($card->decision['choice'] ?? $card->approval)).'. Reopen it in the inbox before you approve it.');
        }
        if (in_array($card->state, [FactoryState::Unknown, FactoryState::Executing, FactoryState::Queued, FactoryState::Failed, FactoryState::TechnicallyBlocked, FactoryState::Interrupted], true)) {
            return self::result($item, $card, 'refused', 'VERIFICATION_NOT_EXECUTED', 'No passing receipt of the required checks is on record for this run. Only a verified change can be approved here.');
        }

        return self::result($item, $card, 'stale', 'CANDIDATE_REPLACED', 'This candidate no longer waits for approval. Read the board again.');
    }

    /** @param  array{candidate: string, run: string, digest: string, workspace: string}  $item */
    private function approveTask(array $item, FactoryCard $card): array
    {
        $task = Task::query()->find($card->taskId);
        if ($task === null || $task->runs()->get()->last()?->id !== $item['run']) {
            return self::result($item, $card, 'stale', 'CANDIDATE_REPLACED', 'The task has another latest run now. Read it before you approve it.');
        }
        $before = $this->status->handle($task);

        try {
            $approved = $this->approve->handle($task->id, true, $item['digest']);
        } catch (RuntimeException $exception) {
            [$code, $message] = CodedMessage::split($exception->getMessage());

            return self::result($item, $card, $code === 'APPROVAL_DIGEST_STALE' ? 'stale' : 'refused', $code ?? 'APPROVAL_REFUSED', $message);
        }
        $again = $before === DisplayStatus::Approved;

        return self::result(
            $item,
            $card,
            $again ? 'already_accepted' : 'accepted',
            null,
            $again ? 'Approved before with this digest. Nothing new was recorded.' : 'Approved. Molly recorded approval_resolved with this digest. It opened no pull request and merged nothing.',
            ['kind' => 'approval_resolved', 'runId' => $approved['run_id'], 'digest' => $item['digest'], 'displayStatus' => $approved['display_status']],
        );
    }

    /** @param  array{candidate: string, run: string, digest: string, workspace: string}  $item */
    private function acceptRun(array $item, FactoryCard $card): array
    {
        $latest = $this->decisions->latest()[$item['candidate']] ?? null;
        if (($latest['choice'] ?? null) === 'accepted') {
            return self::result($item, $card, 'already_accepted', null, 'Accepted before. Nothing new was recorded.', ['kind' => 'inbox_decision', 'item' => $item['candidate'], 'choice' => 'accepted', 'at' => $latest['at']]);
        }
        if ($latest !== null) {
            return self::result($item, $card, 'refused', 'ALREADY_DECIDED', 'A person decided '.str_replace('_', ' ', $latest['choice']).'. Reopen it in the inbox before you approve it.');
        }

        $this->decisions->record([$item['candidate']], 'accepted', 'Accepted on the Factory board for diff sha256 '.$item['digest'].'.');
        $saved = $this->decisions->latest()[$item['candidate']] ?? null;

        return self::result(
            $item,
            $card,
            'accepted',
            null,
            'Accepted in the inbox. The change is not applied or landed: that needs molly-gate approve in a terminal.',
            ['kind' => 'inbox_decision', 'item' => $item['candidate'], 'choice' => 'accepted', 'at' => $saved['at'] ?? null, 'digest' => $item['digest']],
        );
    }

    /**
     * @param  array{candidate: string, run: string, digest: string, workspace: string}  $item
     * @param  array<string, mixed>|null  $receipt
     * @return array{candidate: string, title: string|null, outcome: string, code: string|null, message: string, receipt: array<string, mixed>|null}
     */
    private static function result(array $item, ?FactoryCard $card, string $outcome, ?string $code, string $message, ?array $receipt = null): array
    {
        return ['candidate' => $item['candidate'], 'title' => $card?->title, 'outcome' => $outcome, 'code' => $code, 'message' => $message, 'receipt' => $receipt];
    }
}
