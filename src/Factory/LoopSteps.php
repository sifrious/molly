<?php

namespace Sifrious\Molly\Factory;

/**
 * The twelve steps of the loop for one molly-core run, from the records in its run folder:
 * loop.json, which is the document `molly-core run --loop` read, and loop-result.json, which holds
 * what the facilitator decided. Nothing here decides which step runs next. That is
 * crates/molly-loop/src/facilitator.rs, and only its stored answer is shown. A step is shown as
 * accepted only when that stored answer says the loop moved past it.
 */
final class LoopSteps
{
    public const STEPS = ['hypothesis', 'evidence', 'statement', 'inventory', 'fix', 'system_check', 'plan_comparison', 'drafts', 'publish', 'monitor', 'compare', 'follow_up'];

    public const STATES = ['accepted', 'refused', 'returned', 'stale', 'not_needed', 'stopped', 'not_executed', 'handed_over'];

    private const GROUPS = ['identify' => 3, 'act' => 9, 'maintain' => 12];

    /**
     * @param  array<string, array<string, mixed>>  $documents  loop_document records by file name
     * @param  array<string, mixed>|null  $bound  the loop_bound entry of the journal
     * @return array<string, mixed>
     */
    public function project(array $documents, ?array $bound): array
    {
        $loop = $documents['loop.json'] ?? null;
        $result = $documents['loop-result.json'] ?? null;
        $steps = [];
        foreach (self::STEPS as $index => $step) {
            $steps[$step] = ['step' => $step, 'group' => self::group($index), 'state' => 'not_executed', 'reason' => null, 'detail' => null, 'digest' => null];
        }

        $entries = is_array($loop['document']['run']['entries'] ?? null) ? array_values($loop['document']['run']['entries']) : [];
        $digests = is_array($loop['record_digests'] ?? null) ? $loop['record_digests'] : [];
        $loopSha = $loop['sha256'] ?? null;
        $boundSha = $bound['loop_sha256'] ?? null;
        $source = match (true) {
            $loop === null => 'missing',
            $bound === null => 'unbound',
            $boundSha === $loopSha => 'current',
            default => 'changed',
        };
        $decision = match (true) {
            $result === null => 'missing',
            ($result['document']['loop_sha256'] ?? null) === ($loopSha ?? $boundSha) && $source !== 'changed' => 'current',
            default => 'stale',
        };
        if ($decision === 'current' && $loop !== null && is_array($result['document']['entry'] ?? null)) {
            // What the run handed back is the last entry the facilitator judged.
            $entries[] = $result['document']['entry'];
        }

        $questions = [];
        $messages = [];
        $closed = null;
        foreach ($entries as $index => $entry) {
            if (! is_array($entry)) {
                continue;
            }
            $from = is_string($entry['from'] ?? null) && isset($steps[$entry['from']]) ? $entry['from'] : null;
            switch ($entry['entry'] ?? null) {
                case 'handoff':
                    $step = $entry['record']['step'] ?? null;
                    if (! is_string($step) || ! isset($steps[$step])) {
                        $messages[] = 'Entry '.$index.' hands over a record of no known step.';
                        break;
                    }
                    $digest = $digests[$index] ?? null;
                    $before = $steps[$step];
                    if ($before['state'] === 'returned' && $digest !== null && $digest === $before['digest']) {
                        $steps[$step] = [...$before, 'state' => 'stopped', 'reason' => 'no_progress', 'detail' => 'The step handed back the record that was sent back.'];
                        break;
                    }
                    $steps[$step] = [...$before, 'state' => 'handed_over', 'reason' => null, 'detail' => null, 'digest' => $digest];
                    if ($before['digest'] !== null && $digest !== $before['digest']) {
                        $steps = self::outOfDate($steps, $step);
                    }
                    break;
                case 'need_context':
                case 'challenge':
                    $target = self::holder($steps, $entry['about'] ?? null);
                    if ($target === null) {
                        $messages[] = 'Entry '.$index.' sends back a record that is not in loop.json: '.substr((string) ($entry['about'] ?? ''), 0, 12).'.';
                        break;
                    }
                    $steps[$target] = [
                        ...$steps[$target],
                        'state' => 'returned',
                        'reason' => $entry['entry'].($from === null ? '' : ' from '.$from),
                        'detail' => $entry['entry'] === 'challenge' ? ($entry['reason'] ?? null) : implode('; ', array_filter($entry['missing'] ?? [], is_string(...))),
                    ];
                    $steps = self::outOfDate($steps, $target);
                    break;
                case 'blocked':
                    $question = is_array($entry['question'] ?? null) ? $entry['question'] : [];
                    $questions[(string) ($question['id'] ?? $index)] = [
                        'id' => (string) ($question['id'] ?? $index),
                        'text' => $question['text'] ?? null,
                        'owner' => $question['owner'] ?? null,
                        'affectsPlan' => ($question['affects_plan'] ?? false) === true,
                        'from' => $from,
                    ];
                    break;
                case 'answer':
                    $answered = $questions[(string) ($entry['question'] ?? '')] ?? null;
                    unset($questions[(string) ($entry['question'] ?? '')]);
                    if (($answered['affectsPlan'] ?? false) && $steps['statement']['digest'] !== null) {
                        $steps['statement'] = [...$steps['statement'], 'state' => 'returned', 'reason' => 'answered', 'detail' => 'A person answered a question the plan depends on.'];
                        $steps = self::outOfDate($steps, 'statement');
                    }
                    break;
                case 'not_needed':
                    if ($from !== null) {
                        $steps[$from] = [...$steps[$from], 'state' => 'not_needed', 'reason' => 'not_needed', 'detail' => $entry['reason'] ?? null];
                    }
                    break;
                case 'stopped':
                    if ($from !== null) {
                        $steps[$from] = [...$steps[$from], 'state' => 'stopped', 'reason' => $entry['cause'] ?? null, 'detail' => $entry['known'] ?? null];
                    }
                    break;
                case 'close':
                    $closed = ['reason' => $entry['reason'] ?? null];
                    break;
            }
        }

        if ($source === 'changed') {
            // The run worked from other records than the ones stored now.
            foreach ($steps as $step => $state) {
                if ($state['state'] !== 'not_executed') {
                    $steps[$step] = [...$state, 'state' => 'stale', 'reason' => 'loop_document_changed', 'detail' => 'loop.json changed after the run was bound to it.'];
                }
            }
        }

        $next = $decision === 'current' && is_array($result['document']['next'] ?? null) ? $result['document']['next'] : null;
        if ($next !== null) {
            $steps = self::judged($steps, $next);
        }

        return [
            'source' => $source,
            'decision' => $decision,
            'note' => self::note($source, $decision),
            'steps' => array_values(array_map(fn (array $step): array => array_diff_key($step, ['digest' => true]), $steps)),
            'next' => $next === null ? null : [
                'action' => $next['action'] ?? null,
                'step' => $next['step'] ?? null,
                'why' => $next['reason']['why'] ?? $next['cause'] ?? $next['ending'] ?? null,
                'missing' => array_values(array_filter([...self::list($next['reason']['missing'] ?? null), ...self::list($next['missing'] ?? [])], is_array(...))),
                'questions' => array_values(array_filter(self::list($next['questions'] ?? null), is_array(...))),
                'known' => $next['known'] ?? null,
            ],
            'mayAct' => $decision === 'current' && is_bool($result['document']['may_act'] ?? null) ? $result['document']['may_act'] : null,
            'openQuestions' => array_values($questions),
            'closed' => $closed,
            'messages' => $messages,
        ];
    }

    /**
     * Apply the stored answer of the facilitator. It goes through the steps in order and stops at
     * the first one that is not finished, so every handed-over step before that one was accepted.
     *
     * @param  array<string, array<string, mixed>>  $steps
     * @param  array<string, mixed>  $next
     * @return array<string, array<string, mixed>>
     */
    private static function judged(array $steps, array $next): array
    {
        $at = array_search($next['step'] ?? null, self::STEPS, true);
        $finished = ($next['action'] ?? null) === 'finished';
        foreach (self::STEPS as $index => $step) {
            if ($steps[$step]['state'] === 'handed_over' && ($finished || ($at !== false && $index < $at))) {
                $steps[$step] = [...$steps[$step], 'state' => 'accepted', 'reason' => 'facilitator_moved_past'];
            }
        }
        if ($at === false) {
            return $steps;
        }

        $step = self::STEPS[$at];
        $missing = array_filter([...self::list($next['reason']['missing'] ?? null), ...self::list($next['missing'] ?? [])], is_array(...));
        $lacks = implode('; ', array_map(fn (array $one): string => ($one['field'] ?? 'field').': '.($one['why'] ?? 'missing'), $missing));
        $refused = (($next['reason']['why'] ?? null) === 'refused' || (($next['action'] ?? null) === 'ask_person' && $missing !== [])) && $steps[$step]['state'] === 'handed_over';
        if ($refused) {
            $steps[$step] = [...$steps[$step], 'state' => 'refused', 'reason' => 'refused', 'detail' => $lacks !== '' ? $lacks : null];
        } elseif (($next['action'] ?? null) === 'stopped') {
            $steps[$step] = [...$steps[$step], 'state' => 'stopped', 'reason' => $next['cause'] ?? null, 'detail' => $next['known'] ?? null];
        }

        return $steps;
    }

    /**
     * Put every later step that has a record out of date, as a changed or returned record does.
     *
     * @param  array<string, array<string, mixed>>  $steps
     * @return array<string, array<string, mixed>>
     */
    private static function outOfDate(array $steps, string $changed): array
    {
        $after = false;
        foreach (self::STEPS as $step) {
            if ($after && in_array($steps[$step]['state'], ['handed_over', 'accepted'], true)) {
                $steps[$step] = [...$steps[$step], 'state' => 'stale', 'reason' => 'out_of_date', 'detail' => 'The record of '.$changed.' changed or was sent back after this one.'];
            }
            $after = $after || $step === $changed;
        }

        return $steps;
    }

    /** @param  array<string, array<string, mixed>>  $steps */
    private static function holder(array $steps, mixed $digest): ?string
    {
        foreach ($steps as $step => $state) {
            if (is_string($digest) && $state['digest'] === $digest) {
                return $step;
            }
        }

        return null;
    }

    private static function group(int $index): string
    {
        foreach (self::GROUPS as $group => $end) {
            if ($index < $end) {
                return $group;
            }
        }

        return 'maintain';
    }

    private static function note(string $source, string $decision): string
    {
        return match (true) {
            $source === 'missing' => 'No loop.json is in the run folder, so no step record can be shown. molly-core run --loop does not copy its document there.',
            $source === 'changed' => 'loop.json has other bytes than the run was bound to. Every step record is out of date.',
            $decision === 'missing' => 'No loop-result.json is in the run folder. A handed-over record is shown as handed over, not as accepted.',
            $decision === 'stale' => 'loop-result.json was written for other loop records. No step is shown as accepted from it.',
            $source === 'unbound' => 'The journal has no loop_bound entry, so the run did not check itself against loop.json.',
            default => 'The steps are as the stored facilitator answer left them.',
        };
    }

    /** A stored list, or an empty one when the value is missing or is not a list. */
    private static function list(mixed $value): array
    {
        return is_array($value) ? $value : [];
    }
}
