<?php

namespace Sifrious\Molly\Models;

use Illuminate\Database\Eloquent\Concerns\HasUuids;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Str;
use RuntimeException;
use Sifrious\Molly\Contracts\AttemptRefusal;
use Sifrious\Molly\Redaction\RedactedJson;
use Sifrious\Molly\Redaction\RedactsPrompt;

class Task extends Model
{
    use HasUuids;
    use RedactsPrompt;

    protected $table = 'molly_tasks';

    protected $fillable = ['nickname', 'prompt', 'workspace', 'paths', 'test_path', 'test_digest', 'allow_test_edits', 'status', 'source', 'stop_requested_at', 'context_snapshot', 'worker_id', 'claimed_at', 'lease_expires_at', 'heartbeat_at', 'attempt_number', 'idempotency_key', 'project_id', 'workspace_id', 'repository_id', 'repository_remote_identity', 'checkout_id', 'checkout_kind', 'base_sha', 'branch', 'bloom_workspace_id', 'ticket'];

    protected $attributes = ['status' => 'pending'];

    /** The error for a task that is not saved. */
    public const NOT_FOUND = 'TASK_NOT_FOUND: No saved task has that name or ID. List saved tasks with php artisan molly:tasks.';

    public static function findByReference(string $reference): ?self
    {
        $reference = strtolower(trim($reference));

        return Str::isUuid($reference)
            ? static::find($reference)
            : static::where('nickname', $reference)->first();
    }

    /** The task with this name or ID; refuses a name or ID that no task has. */
    public static function findOrRefuse(string $reference): self
    {
        return static::findByReference($reference) ?? throw new RuntimeException(self::NOT_FOUND);
    }

    public function reference(): string
    {
        return $this->nickname ?? $this->id;
    }

    /** The command a person runs to approve and lock this task's Pest test. */
    public function lockTestCommand(): string
    {
        return 'php artisan molly:lock-test '.$this->reference().' --approve';
    }

    /** The project journal in this task's workspace, when molly:journal --project has written one. */
    public function projectJournal(): ?string
    {
        $path = $this->workspace.'/.molly/JOURNAL.md';

        return is_file($path) ? $path : null;
    }

    /**
     * The run settings this task overrides, in the shape RunSettings::layer takes.
     *
     * @return array<string, mixed>
     */
    public function settingsOverrides(): array
    {
        $overrides = $this->context_snapshot['settings_overrides'] ?? null;

        return is_array($overrides) ? $overrides : [];
    }

    public static function validateTicket(?string $ticket): ?string
    {
        if ($ticket === null || trim($ticket) === '') {
            return null;
        }

        $ticket = strtoupper(trim($ticket));
        if (! preg_match('/\A[A-Z][A-Z0-9]{0,9}-[1-9][0-9]{0,8}\z/', $ticket)) {
            throw new RuntimeException('TICKET_INVALID: Use a Linear ticket id such as MME-123.');
        }

        return $ticket;
    }

    public static function validateNickname(string $nickname, ?string $exceptId = null): string
    {
        $nickname = strtolower(trim($nickname));
        if (! preg_match('/\A[a-z][a-z0-9-]{0,63}\z/', $nickname) || Str::isUuid($nickname)) {
            throw new RuntimeException('TASK_NAME_INVALID: Use 1 to 64 letters, numbers, or hyphens, starting with a letter. UUIDs cannot be task names.');
        }

        $query = static::where('nickname', $nickname);
        if ($exceptId !== null) {
            $query->whereKeyNot($exceptId);
        }
        if ($query->exists()) {
            throw new RuntimeException('TASK_NAME_TAKEN: Another task already uses that name. Choose another name.');
        }

        return $nickname;
    }

    protected function casts(): array
    {
        return ['paths' => 'array', 'allow_test_edits' => 'boolean', 'source' => RedactedJson::class, 'stop_requested_at' => 'datetime', 'context_snapshot' => RedactedJson::class.':settings', 'claimed_at' => 'datetime', 'lease_expires_at' => 'datetime', 'heartbeat_at' => 'datetime', 'attempt_number' => 'integer'];
    }

    /**
     * Change `source` as the row holds it now. The copy on this model may be older than what another
     * process saved since, so the function gets the current `source`, and the row it came from.
     *
     * @param  callable(array<string, mixed>, self): array<string, mixed>  $change
     */
    public function changeSource(callable $change): void
    {
        DB::transaction(function () use ($change): void {
            // Write before reading. SQLite has no row locks: a second process waits for a transaction
            // that writes first, and fails at once in a transaction that has already read.
            static::whereKey($this->id)->touch();

            $row = static::lockForUpdate()->findOrFail($this->id);

            $row->source = $change($row->source ?? [], $row);
            $row->save();

            $this->attributes['source'] = $row->attributes['source'];
            $this->syncOriginalAttribute('source');
        });
    }

    /**
     * The task as JSON prints it. The lock of its test is printed as testLock() describes it.
     *
     * @return array<string, mixed>
     */
    public function attributesToArray(): array
    {
        $attributes = parent::attributesToArray();
        if (array_key_exists('source', $attributes)) {
            $attributes['source'] = $this->printedSource();
        }

        return $attributes;
    }

    /** @return array<string, mixed>|null */
    public function printedSource(): ?array
    {
        $lock = $this->testLock();
        if ($lock === null) {
            return $this->source;
        }

        $source = $this->source;
        $source['test_lock'] = $lock;

        return $source;
    }

    /**
     * The approved lock of the Pest test, or null when nobody locked it. The approved digest and the
     * number of runs before the lock are worked out here, because `source` does not repeat them.
     *
     * @return array<string, mixed>|null
     */
    public function testLock(): ?array
    {
        $lock = $this->source['test_lock'] ?? null;
        if (! is_array($lock) || ! isset($lock['approved_by'])) {
            return null;
        }
        $baseline = array_intersect_key($lock, ['red_baseline' => true]);
        $runs = array_key_exists('after_run', $lock) ? ['runs_before' => self::runsBefore($this->runIds(), $lock['after_run'])] : [];
        $approval = array_diff_key($lock, ['after_digest' => true, 'after_run' => true, 'red_baseline' => true]);

        return [
            'before_digest' => null,
            'after_digest' => $this->test_digest,
            ...$approval,
            ...$runs,
            ...$baseline,
        ];
    }

    public function runs(): HasMany
    {
        return $this->hasMany(Run::class)->oldest()->orderBy('id');
    }

    /** @return list<string> */
    private function runIds(): array
    {
        return $this->runs()->pluck('id')->all();
    }

    /**
     * How many of a task's runs, oldest first, were there when the test was locked after the given
     * run: none when there is no such run.
     *
     * @param  list<string>  $runIds
     */
    public static function runsBefore(array $runIds, mixed $afterRun): int
    {
        $position = array_search($afterRun, $runIds, true);
        if ($position === false) {
            return 0;
        }

        return $position + 1;
    }

    /** Attempts counted against molly.max_attempts, including unsuccessful code-changing attempts. */
    public function attemptsUsed(): int
    {
        $runs = $this->runs()->toBase()->get(['id', 'report']);

        return $runs
            ->slice($this->runsBeforeLock($runs->pluck('id')->all()))
            ->reject(fn (object $run): bool => self::isSeamCheck($run->report))
            ->count();
    }

    /**
     * How many runs came before the first test lock. Pass the complete history: the last run before
     * the lock can be a seam check, so look for it before those are left out.
     *
     * @param  list<string>  $runIds
     */
    private function runsBeforeLock(array $runIds): int
    {
        return self::runsBefore($runIds, $this->source['test_lock']['after_run'] ?? null);
    }

    /** Whether the saved report is of a seam verification request, which changes no code. */
    private static function isSeamCheck(mixed $report): bool
    {
        $step = json_decode((string) $report, true)['seam']['step_id'] ?? null;

        return is_string($step) && $step !== '';
    }

    /**
     * The fingerprint of the latest failed run in the implementation scope
     * and how many runs in that scope failed with the same fingerprint.
     *
     * An authoring run whose test cannot run adds the causes of that check.
     *
     * @return array{digest: string, failures: int, authored_test_causes?: list<string>}|null
     */
    public function repeatedFailure(): ?array
    {
        $runs = $this->runs()->get();
        $fingerprints = $runs
            ->slice($this->runsBeforeLock($runs->modelKeys()))
            ->reject(fn (Run $run): bool => self::isSeamCheck($run->getRawOriginal('report')))
            ->filter(fn (Run $run): bool => $run->status === 'failed')
            ->map(fn (Run $run): mixed => $run->report['failure_fingerprint'] ?? null)
            ->filter(fn (mixed $fingerprint): bool => is_string($fingerprint['digest'] ?? null))
            ->values();
        if ($fingerprints->isEmpty()) {
            return null;
        }

        $latest = $fingerprints->last();
        $repeated = ['digest' => $latest['digest'], 'failures' => $fingerprints->filter(fn (array $fingerprint): bool => $fingerprint['digest'] === $latest['digest'])->count()];
        $causes = $latest['inputs']['authored_test'] ?? null;

        return is_array($causes) ? [...$repeated, 'authored_test_causes' => array_values(array_filter($causes, is_string(...)))] : $repeated;
    }

    /**
     * The check of the test the latest authoring run wrote, while the test is
     * still writable, or null when there is none.
     *
     * @return array<string, mixed>|null
     */
    public function latestAuthoredTest(): ?array
    {
        if (! $this->allow_test_edits) {
            return null;
        }
        $check = $this->runs()->get()->last()?->report['authored_test'] ?? null;

        return is_array($check) && is_string($check['classification'] ?? null) ? $check : null;
    }

    /**
     * The next command for a test-authoring task once its authored test was
     * checked. A test that cannot run goes back to Molly for a rewrite while
     * attempts remain; otherwise a person reviews or repairs it and locks it.
     * $refusal says why a broken test may not have another attempt, or is null when it may.
     *
     * @param  array<string, mixed>  $check
     * @return array{command: string, reason: string}
     */
    public function authoringNextStep(array $check, ?AttemptRefusal $refusal): array
    {
        foreach ($check['causes'] ?? [] as $cause) {
            if (is_array($cause) && ($cause['cause'] ?? null) === 'pest_run_failed') {
                $attempt = 'php artisan molly:'.($this->status === 'pending' ? 'start' : 'retry').' '.$this->reference();

                return ['command' => $attempt, 'reason' => 'Fix the test environment before running Molly again. '.($cause['explanation'] ?? '')];
            }
        }
        if (($check['test_broken'] ?? false) !== true) {
            return ['command' => $this->lockTestCommand(), 'reason' => 'Review '.$this->test_path.', then lock it.'];
        }

        $attempt = 'php artisan molly:'.($this->status === 'pending' ? 'start' : 'retry').' '.$this->reference();

        return match ($refusal) {
            null => ['command' => $attempt, 'reason' => 'Have Molly rewrite '.$this->test_path.' with guidance for this cause.'],
            AttemptRefusal::LimitInvalid, AttemptRefusal::BudgetInvalid => ['command' => $attempt, 'reason' => $refusal->correction().'.'],
            AttemptRefusal::LimitReached, AttemptRefusal::BudgetExhausted => ['command' => $this->lockTestCommand(), 'reason' => 'Molly has no attempts left for this test. Edit '.$this->test_path.' to fix the cause, then lock it.'],
        };
    }

    /**
     * One plain sentence per cause of an authored test check, naming the
     * cause code and up to five affected tests.
     *
     * @param  array<string, mixed>  $check
     * @return list<string>
     */
    public static function authoredTestProblems(array $check): array
    {
        $lines = [];
        foreach ($check['causes'] ?? [] as $cause) {
            if (! is_array($cause) || ! is_string($cause['cause'] ?? null)) {
                continue;
            }
            $tests = array_values(array_filter($cause['tests'] ?? [], is_string(...)));
            $listed = array_slice($tests, 0, 5);
            $lines[] = ($cause['explanation'] ?? 'The test cannot run.').' ('.$cause['cause'].')'
                .($listed === [] ? '' : ' Affected tests: '.implode('; ', $listed).(count($tests) > 5 ? '; and '.(count($tests) - 5).' more' : '').'.');
        }

        return $lines;
    }

    /**
     * Why an implementation run may not start yet, or null when it may.
     * A task whose Pest test was authored and locked needs a RED baseline
     * that failed for missing behavior, unless it opted out at creation.
     */
    public function redBaselineError(): ?string
    {
        $lock = $this->source['test_lock'] ?? null;
        if ($this->allow_test_edits || ! is_array($lock) || ($this->source['red_baseline_required'] ?? true) === false) {
            return null;
        }

        $baseline = $lock['red_baseline'] ?? null;
        if (! is_array($baseline) || ! is_string($baseline['classification'] ?? null)) {
            return 'RED_BASELINE_MISSING: Molly has no RED run of the locked Pest test. Run molly:lock-test --approve to record one before implementation.';
        }
        if ($baseline['classification'] !== 'missing_behavior') {
            return 'RED_BASELINE_INVALID: The locked Pest test run was classified as '.$baseline['classification']
                .(is_string($baseline['reason'] ?? null) ? ' ('.$baseline['reason'].')' : '')
                .'. Fix the test so it fails only for missing behavior, then run molly:lock-test --approve again.';
        }
        if (($baseline['test_digest'] ?? null) !== $this->test_digest) {
            return 'RED_BASELINE_INVALID: The RED baseline was recorded against a different test digest. Run molly:lock-test --approve again.';
        }

        return null;
    }
}
