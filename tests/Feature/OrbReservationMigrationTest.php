<?php

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;
use Illuminate\Support\Str;
use Sifrious\Molly\Models\Orb;

/*
 * Before reserved_attempt, an Orb was busy while its row named a task that was not completed. The
 * migration says for which attempt each of these reservations is, so that the rule answers the same
 * for them, and takes out those that no attempt will use.
 */

function runReservationMigration(string $direction = 'up'): void
{
    (require dirname(__DIR__, 2).'/database/migrations/2026_12_12_140000_add_reserved_attempt_to_molly_orbs_table.php')->{$direction}();
}

/** The task of each Orb from before the column (status, attempt number, whether the Orb is revoked), and the attempt its reservation is for. */
const ORBS_BEFORE_RESERVED_ATTEMPT = [
    'completed' => ['completed', 1, false, null],
    'failed' => ['failed', 2, false, 3],
    'missing' => [null, null, false, null],
    'pending' => ['pending', 0, false, 1],
    'revoked-failed' => ['failed', 1, true, null],
    'revoked-pending' => ['pending', 0, true, null],
    'revoked-running' => ['running', 2, true, 2],
    'running' => ['running', 1, false, 1],
    'stopped' => ['stopped', 1, false, 2],
];

/** Save these Orbs as they were before the column, and return the reservation each one has after it. */
function saveOrbsBeforeReservedAttempt(): array
{
    runReservationMigration('down');
    $orb = ['provider' => 'local', 'device' => 'mac', 'runtime' => 'amp', 'repository_path' => '/r', 'repository_git_dir' => '/r/.git', 'worktree_root' => '/orbs', 'health' => 'healthy'];
    $expected = [];
    foreach (ORBS_BEFORE_RESERVED_ATTEMPT as $name => [$status, $attempt, $revoked, $reserved]) {
        $task = (string) Str::uuid();
        if ($status !== null) {
            DB::table('molly_tasks')->insert(['id' => $task, 'prompt' => 'Return Hello.', 'workspace' => '/orbs/'.$name, 'paths' => '[]', 'test_path' => 'tests/HelloTest.php', 'status' => $status, 'attempt_number' => $attempt]);
        }
        DB::table('molly_orbs')->insert([...$orb, 'id' => (string) Str::uuid(), 'name' => $name, 'current_task_id' => $task, 'reserved_at' => '2026-12-12 10:00:00', 'reserved_prompt_sha256' => str_repeat('a', 64), 'revoked_at' => $revoked ? '2026-12-12 11:00:00' : null]);
        $expected[$name] = $reserved === null ? [null, null, null, null] : [$task, $reserved, '2026-12-12 10:00:00', str_repeat('a', 64)];
    }
    DB::table('molly_orbs')->insert([...$orb, 'id' => (string) Str::uuid(), 'name' => 'a-free-one']);

    return ['a-free-one' => [null, null, null, null], ...$expected];
}

/** @return array<string, array{0: ?string, 1: ?int, 2: ?string, 3: ?string}> the reservation of each Orb, by name */
function storedReservations(): array
{
    return DB::table('molly_orbs')->orderBy('name')->get()
        ->mapWithKeys(fn (object $orb): array => [$orb->name => [$orb->current_task_id, $orb->reserved_attempt ?? null, $orb->reserved_at, $orb->reserved_prompt_sha256]])->all();
}

it('says which attempt each reservation is for, and takes out those that no attempt will use', function (): void {
    $expected = saveOrbsBeforeReservedAttempt();
    runReservationMigration();

    expect(storedReservations())->toBe($expected)
        // Every Orb that keeps a reservation is busy, as it was, and the others are free.
        ->and(Orb::held()->orderBy('name')->pluck('name')->all())->toBe(['failed', 'pending', 'revoked-running', 'running', 'stopped']);
});

it('changes nothing when it runs again, also after it was stopped between two rows', function (): void {
    $expected = saveOrbsBeforeReservedAttempt();
    runReservationMigration();
    runReservationMigration();
    expect(storedReservations())->toBe($expected);

    // The column is there and some rows are filled. A task that ran since keeps its own number.
    DB::table('molly_orbs')->whereIn('name', ['failed', 'running'])->update(['reserved_attempt' => null]);
    DB::table('molly_tasks')->where('workspace', '/orbs/pending')->update(['status' => 'failed', 'attempt_number' => 1]);
    runReservationMigration();
    expect(storedReservations())->toBe($expected);
});

it('rolls back to rows that hold an Orb exactly when the reservation did', function (): void {
    $expected = saveOrbsBeforeReservedAttempt();
    runReservationMigration();
    // These two attempts ended after the migration, and nothing cleared their reservations.
    DB::table('molly_tasks')->where('workspace', '/orbs/pending')->update(['status' => 'failed', 'attempt_number' => 1]);
    DB::table('molly_tasks')->where('workspace', '/orbs/running')->update(['status' => 'stopped']);
    runReservationMigration('down');
    runReservationMigration('down');

    expect(Schema::hasColumn('molly_orbs', 'reserved_attempt'))->toBeFalse()
        ->and(array_keys(array_filter(storedReservations(), fn (array $reservation): bool => $reservation[0] !== null)))->toBe(['failed', 'revoked-running', 'stopped'])
        ->and(storedReservations()['pending'])->toBe([null, null, null, null])
        ->and(storedReservations()['failed'])->toBe([$expected['failed'][0], null, ...array_slice($expected['failed'], 2)]);
    runReservationMigration();
    expect(storedReservations()['failed'])->toBe($expected['failed']);
});
