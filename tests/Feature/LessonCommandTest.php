<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Illuminate\Testing\Fluent\AssertableJson;
use Sifrious\Molly\Actions\CreatePlan;
use Sifrious\Molly\Actions\CreateSeamPlan;
use Sifrious\Molly\Actions\FindLessons;
use Sifrious\Molly\Actions\ReviewChanges;
use Sifrious\Molly\Actions\WriteSeamTests;
use Sifrious\Molly\Lessons\LessonMap;
use Sifrious\Molly\Mcp\MollyLesson;
use Sifrious\Molly\Mcp\MollyServer;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\SeamRevision;

require_once __DIR__.'/../Support/SeamFixtures.php';

beforeEach(function () {
    $this->tuitorPacks = sys_get_temp_dir().'/molly-tuitor-'.bin2hex(random_bytes(6));
    $this->lockedPaths = [];
    config(['molly.tuitor.packs' => $this->tuitorPacks]);
});

afterEach(function () {
    foreach (array_reverse($this->lockedPaths) as $path) {
        chmod($path, is_dir($path) ? 0755 : 0644);
    }
    File::deleteDirectory($this->tuitorPacks);
});

/** Take every permission away from a path; afterEach gives them back, last locked first. */
function lockLessonPath(string $path): void
{
    test()->lockedPaths = [...test()->lockedPaths, $path];
    chmod($path, 0000);
    clearstatcache();
}

/** Run a callback with environment variables set as an .env file would set them, then restore the old values. */
function withLessonEnv(array $values, Closure $callback): mixed
{
    $old = array_map(fn (string $name): array => [$_SERVER[$name] ?? null, $_ENV[$name] ?? null, getenv($name)], array_combine(array_keys($values), array_keys($values)));
    foreach ($values as $name => $value) {
        $_SERVER[$name] = $_ENV[$name] = $value;
        putenv("{$name}={$value}");
    }
    try {
        return $callback();
    } finally {
        foreach ($old as $name => [$server, $env, $put]) {
            $server === null ? $_SERVER = array_diff_key($_SERVER, [$name => true]) : $_SERVER[$name] = $server;
            $env === null ? $_ENV = array_diff_key($_ENV, [$name => true]) : $_ENV[$name] = $env;
            putenv($put === false ? $name : "{$name}={$put}");
        }
    }
}

/** A pack version folder whose Tuitor digest is LESSON_FIXTURE_DIGEST. The symbolic link and .DS_Store do not count. */
function writeLessonFixturePack(string $folder): void
{
    File::ensureDirectoryExists($folder.'/starter/src');
    File::put($folder.'/pack.json', "{\"pack_id\":\"fixture\"}\n");
    File::put($folder.'/B.txt', "upper\n");
    File::put($folder.'/a.txt', "lower\n");
    File::put($folder.'/starter/src/main.php', "<?php\n");
    File::put($folder.'/starter/.DS_Store', 'ignored');
    symlink($folder.'/a.txt', $folder.'/link.txt');
}

function lessonCli(array $arguments, int $exit = 0): array
{
    expect(Artisan::call('molly:lesson', [...$arguments, '--json' => true]))->toBe($exit);

    return json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);
}

function lessonMcp(array $arguments, bool $failed = false): array
{
    $structured = null;
    $response = MollyServer::tool(MollyLesson::class, $arguments);
    $failed ? $response->assertHasErrors() : $response->assertOk();
    $response->assertStructuredContent(function (AssertableJson $json) use (&$structured) {
        $structured = $json->toArray();

        return $json->etc();
    });

    return $structured;
}

it('gives every Tarpit check and every catalogue seam exactly one entry in the bundled map, with no repeated key', function () {
    // decode() throws on a key repeated within one object, which json_decode alone would hide.
    $map = LessonMap::decode(File::get(dirname(__DIR__, 2).'/'.LessonMap::PATH));
    $ids = array_column(json_decode(File::get(dirname(__DIR__, 2).'/resources/seams/catalogue.json'), true, flags: JSON_THROW_ON_ERROR)['seams'], 'source_guide_id');

    expect(LessonMap::problems($map, $ids))->toBe([])
        ->and($ids)->toHaveCount(155)
        ->and([...array_keys($map['tarpit']), ...array_keys($map['seams'])])->toBe([...LessonMap::TARPIT_CODES, ...$ids]);
});

it('says plainly that Tuitor is absent, lists the lesson as unavailable, and exits successfully', function () {
    $result = lessonCli(['subject' => 'D']);

    expect($result)->toMatchArray(['schema_version' => 1, 'tuitor' => ['packs' => $this->tuitorPacks, 'found' => false], 'finding' => null])
        ->and($result['map'])->toBe(['path' => LessonMap::PATH, 'sha256' => hash_file('sha256', dirname(__DIR__, 2).'/'.LessonMap::PATH)])
        ->and($result['subjects'])->toHaveCount(1)
        ->and($result['subjects'][0])->toMatchArray(['kind' => 'tarpit', 'id' => 'D', 'status' => 'mapped'])
        ->and($result['subjects'][0]['lessons'][0])->toMatchArray(['pack_id' => 'design-patterns-03', 'version' => 1, 'installed_digest' => null,
            'availability' => 'unavailable', 'reason' => 'TUITOR_PACKS_NOT_FOUND', 'command' => 'tuitor start design-patterns-03@1'])
        ->and(lessonCli(['subject' => 'A'])['subjects'][0])->toBe(['kind' => 'tarpit', 'id' => 'A', 'status' => 'unmapped', 'reason' => null, 'lessons' => []]);

    expect(Artisan::call('molly:lesson', ['subject' => 'D']))->toBe(0)
        ->and(Artisan::output())->toContain('No Tuitor packs folder at '.$this->tuitorPacks)->toContain('A passing Molly check is not mastery.')
        ->toContain('Tuitor has not published these packs yet');

    expect(Artisan::call('molly:lesson', ['subject' => 'A']))->toBe(0)
        ->and(Artisan::output())->not->toContain('Tuitor has not published');
});

it('says a withheld seam is withheld, with its public reason, and does not call it unmapped', function () {
    $reason = 'withheld until the Tuitor content license decision (MME-9020)';
    $withheld = array_values(array_filter(lessonCli([])['subjects'], fn (array $subject): bool => $subject['status'] === 'withheld'));

    expect(array_column($withheld, 'id'))->toBe(['MME-6520', 'MME-6522', 'MME-6536', 'MME-6538'])
        ->and(array_unique(array_column($withheld, 'reason')))->toBe([$reason])
        ->and(lessonMcp(['subject' => 'MME-6520']))->toBe(lessonCli(['subject' => 'MME-6520']));

    expect(Artisan::call('molly:lesson', ['subject' => 'MME-6520']))->toBe(0)
        ->and(Artisan::output())->toContain("Withheld: MME-6520, {$reason}.")->not->toContain('No Tuitor lesson is mapped');
});

it('finds every mapped lesson current in the Tuitor packs export named by MOLLY_TUITOR_PACKS_EXPORT', function () {
    // The only check that catches a wrong but well-formed digest in the map, or a Tuitor pack that changed after it
    // was mapped: every other test accepts any lowercase SHA-256. docs/lessons.md says how to make the export.
    $export = env('MOLLY_TUITOR_PACKS_EXPORT');
    if (! is_string($export) || $export === '') {
        $this->markTestSkipped('Set MOLLY_TUITOR_PACKS_EXPORT to a git archive export of Tuitor\'s seeds/packs to compare the map digests with Tuitor.');
    }
    config(['molly.tuitor.packs' => $export]);

    $result = lessonCli([]);
    $states = [];
    foreach (array_merge(...array_column($result['subjects'], 'lessons')) as $lesson) {
        $states[$lesson['pack_id'].'@'.$lesson['version']] = $lesson['availability'].($lesson['reason'] === null ? '' : " ({$lesson['reason']})");
    }
    ksort($states);
    $map = json_decode(File::get(dirname(__DIR__, 2).'/'.LessonMap::PATH), true, flags: JSON_THROW_ON_ERROR);

    expect($result['tuitor']['found'])->toBeTrue()
        ->and(array_keys($states))->toBe(array_keys($map['packs']))
        ->and(array_unique($states))->toBe([array_key_first($states) => 'current']);
});

it('returns the same JSON through molly:lesson and molly_lesson, for one seam and for every entry', function () {
    writeLessonFixturePack($this->tuitorPacks.'/laravel-03/1');
    $ids = array_column(json_decode(File::get(dirname(__DIR__, 2).'/resources/seams/catalogue.json'), true, flags: JSON_THROW_ON_ERROR)['seams'], 'source_guide_id');

    $all = lessonCli([]);

    expect(lessonMcp(['subject' => 'MME-6461']))->toBe(lessonCli(['subject' => 'MME-6461']))
        ->and(lessonMcp([]))->toBe($all)
        ->and(array_column($all['subjects'], 'id'))->toBe([...LessonMap::TARPIT_CODES, ...$ids])
        ->and($all['tuitor']['found'])->toBeTrue();
});

it('hashes the local pack as Tuitor does, marks a changed copy stale, names newer versions, and returns no pack content', function () {
    writeLessonFixturePack($this->tuitorPacks.'/laravel-03/1');

    [$designPatterns, $laravel] = lessonCli(['subject' => 'MME-6461'])['subjects'][0]['lessons'];

    expect($designPatterns)->toMatchArray(['pack_id' => 'design-patterns-02', 'availability' => 'unavailable', 'reason' => 'PACK_NOT_INSTALLED'])
        ->and($laravel)->toMatchArray(['pack_id' => 'laravel-03', 'installed_digest' => LESSON_FIXTURE_DIGEST, 'availability' => 'stale',
            'reason' => 'PACK_DIGEST_CHANGED', 'newer_versions' => []]);

    File::put($this->tuitorPacks.'/laravel-03/1/pack.json', json_encode(['concepts' => [['concept_id' => 'secret-concept', 'name' => 'Secret concept name']],
        'standards' => [['standard_id' => 's1', 'goal' => 'Secret goal', 'check_spec' => ['conditions' => [['kind' => 'answer_in', 'any_of' => ['secret answer']]]]]],
        'hints' => [['standard_id' => 's1', 'hint_no' => 1, 'text' => 'Secret hint']]]));
    File::ensureDirectoryExists($this->tuitorPacks.'/laravel-03/2');
    $result = lessonCli(['subject' => 'MME-6463']);

    expect($result['subjects'][0]['lessons'][0])->toMatchArray(['availability' => 'stale', 'reason' => 'PACK_DIGEST_CHANGED', 'newer_versions' => [2]])
        ->and($result['subjects'][0]['lessons'][0]['installed_digest'])->not->toBe(LESSON_FIXTURE_DIGEST)
        ->and(strtolower(json_encode($result)))->not->toContain('secret');
});

it('reports a pack Molly cannot read as PACK_UNREADABLE, checks the others, and prints no PHP warning', function () {
    skipWhenRootIgnoresPermissions();
    writeLessonFixturePack($this->tuitorPacks.'/laravel-03/1');
    writeLessonFixturePack($this->tuitorPacks.'/design-patterns-02/1');
    $reasons = fn (): array => array_column(lessonCli(['subject' => 'MME-6461'])['subjects'][0]['lessons'], 'reason', 'pack_id');

    foreach (['/laravel-03/1/pack.json', '/laravel-03/1/starter', '/laravel-03/1', '/laravel-03'] as $locked) {
        lockLessonPath($this->tuitorPacks.$locked);

        expect($reasons())->toBe(['design-patterns-02' => 'PACK_DIGEST_CHANGED', 'laravel-03' => 'PACK_UNREADABLE'], $locked);
        chmod($this->tuitorPacks.$locked, str_contains($locked, '.json') ? 0644 : 0755);
    }
    lockLessonPath($this->tuitorPacks);
    $result = lessonCli(['subject' => 'MME-6461']);

    expect($result['tuitor']['found'])->toBeTrue()
        ->and(array_column($result['subjects'][0]['lessons'], 'reason'))->toBe(['PACK_UNREADABLE', 'PACK_UNREADABLE'])
        ->and(lessonMcp(['subject' => 'MME-6461']))->toBe($result)
        ->and(Artisan::call('molly:lesson', ['subject' => 'MME-6461']))->toBe(0)
        ->and(Artisan::output())->toContain('PACK_UNREADABLE')->not->toContain('Warning')->not->toContain('Permission denied')->not->toContain('No Tuitor packs folder');
});

it('treats an empty MOLLY_TUITOR_PACKS or TUITOR_HOME as unset, as Tuitor does', function () {
    $packs = fn (array $env): string => withLessonEnv([...['MOLLY_TUITOR_PACKS' => '', 'TUITOR_HOME' => '', 'HOME' => '/home/learner'], ...$env],
        fn (): string => (require dirname(__DIR__, 2).'/config/molly.php')['tuitor']['packs']);

    expect($packs([]))->toBe('/home/learner/.tuitor/packs')
        ->and($packs(['HOME' => '/home/learner/']))->toBe('/home/learner/.tuitor/packs')
        ->and($packs(['TUITOR_HOME' => '/opt/tuitor']))->toBe('/opt/tuitor/packs')
        ->and($packs(['TUITOR_HOME' => '/opt/tuitor', 'MOLLY_TUITOR_PACKS' => '/srv/packs']))->toBe('/srv/packs');
});

/** @return array{0: string, 1: SeamRevision, 2: Run} A written seam revision with one review whose findings are D, then Z. */
function lessonFinding(): array
{
    $workspace = seamApplicationFixture();
    test()->mock(ReviewChanges::class)->shouldNotReceive('handle');
    $plan = app(CreatePlan::class)->handle('Verify readiness.', false);
    $revision = app(CreateSeamPlan::class)->handle($plan->id, $workspace, 'laravel-framework/controllers', seamHttpContract());
    $revision = app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    $finding = ['classification' => 'accidental', 'severity' => 'warning', 'path' => 'app/Http/Controllers/ReadyController.php', 'line' => 1,
        'problem' => 'Private source detail.', 'recommendation' => 'None.'];
    $run = Run::create(['task_id' => $revision->task_id, 'prompt' => 'Review', 'workspace' => $workspace, 'status' => 'completed',
        'report' => ['review' => ['checks' => [], 'findings' => [['code' => 'D', ...$finding], ['code' => 'Z', ...$finding]]]]]);

    return [$workspace, $revision, $run];
}

it('opens the lessons for a saved finding and its seam without returning the finding text', function () {
    [$workspace, $revision, $run] = lessonFinding();
    $options = ['--revision' => $revision->id, '--finding' => $run->id.':0', '--workspace' => $workspace];

    $result = lessonCli($options);

    expect($result['finding'])->toMatchArray(['revision' => $revision->id, 'key' => $run->id.':0', 'code' => 'D', 'seam' => 'MME-6433',
        'reference' => 'accepted', 'reason' => null, 'snapshot' => 'verified'])
        ->and($result['finding']['graph_digest'])->toMatch('/\A[a-f0-9]{64}\z/')
        ->and(array_map(fn (array $subject): array => [$subject['kind'], $subject['id'], $subject['status']], $result['subjects']))
        ->toBe([['tarpit', 'D', 'mapped'], ['seam', 'MME-6433', 'unmapped']])
        ->and(json_encode($result))->not->toContain('Private source detail')
        ->and(lessonMcp(['revision' => $revision->id, 'finding' => $run->id.':0', 'workspace' => $workspace]))->toBe($result)
        ->and(lessonCli([...$options, '--finding' => $run->id.':1'], 1)['error']['code'])->toBe('FINDING_CODE_INVALID')
        ->and(lessonCli([...$options, '--finding' => $run->id.':9'], 1)['error']['code'])->toBe('FINDING_UNKNOWN')
        ->and(lessonCli([...$options, '--revision' => (string) Str::uuid()], 1)['error'])->toMatchArray(['code' => 'REVISION_UNKNOWN',
            'next_action' => 'Pass the revision ID that molly:seam plan returned for this workspace.']);

    File::deleteDirectory($workspace);
});

it('says the seam lesson is unknown when the revision snapshot was rejected, instead of dropping it silently', function () {
    [$workspace, $revision, $run] = lessonFinding();
    $snapshot = $revision->snapshot;
    $snapshot['preview']['contract']['path'] = 'app/Elsewhere.php';
    DB::table('molly_seam_revisions')->where('id', $revision->id)->update(['snapshot' => json_encode($snapshot)]);
    $options = ['--revision' => $revision->id, '--finding' => $run->id.':0', '--workspace' => $workspace];

    $result = lessonCli($options);

    expect($result['finding'])->toMatchArray(['code' => 'D', 'seam' => null, 'reference' => 'rejected', 'reason' => 'revision_files_unknown', 'snapshot' => 'rejected'])
        ->and(array_column($result['subjects'], 'id'))->toBe(['D'])
        ->and(lessonMcp(['revision' => $revision->id, 'finding' => $run->id.':0', 'workspace' => $workspace]))->toBe($result);

    expect(Artisan::call('molly:lesson', $options))->toBe(0)
        ->and(Artisan::output())->toContain('The seam lesson is unknown')->toContain('Only the Tarpit lesson is listed.');

    File::deleteDirectory($workspace);
});

it('reports a missing, broken or repeated-key lesson map as LESSON_MAP_INVALID through molly:lesson and molly_lesson', function () {
    // FindLessons reads this file instead of the bundled map, so no test writes a tracked file.
    $path = $this->tuitorPacks.'/map/lessons.json';
    $this->app->when(FindLessons::class)->needs('$map')->give($path);
    $bundled = File::get(dirname(__DIR__, 2).'/'.LessonMap::PATH);
    $cases = [
        [null, 'is missing or unreadable.', null],
        ['{"schema_version": 1,', 'is not valid JSON.', 'Syntax error'],
        [str_replace('"schema_version": 1,', '"schema_version": 1, "schema_version": 1,', $bundled), 'repeats a key within one object.', ['schema_version']],
    ];

    File::ensureDirectoryExists(dirname($path));
    foreach ($cases as [$bytes, $problem, $observed]) {
        if ($bytes !== null) {
            File::put($path, $bytes);
        }
        $error = lessonCli(['subject' => 'D'], 1)['error'];

        expect($error)->toMatchArray(['code' => 'LESSON_MAP_INVALID', 'message' => 'LESSON_MAP_INVALID: The bundled lesson map '.$problem, 'observed' => $observed,
            'file' => LessonMap::PATH, 'next_action' => 'Restore '.LessonMap::PATH.' from the Molly release.'])
            ->and(lessonMcp(['subject' => 'D'], failed: true))->toBe(['error' => $error]);
    }
});

it('refuses an unknown subject and a subject mixed with a finding', function () {
    expect(lessonCli(['subject' => 'MME-1'], 1)['error'])->toMatchArray(['code' => 'LESSON_SUBJECT_UNKNOWN', 'observed' => 'MME-1']);

    foreach ([['subject' => 'D', 'revision' => (string) Str::uuid(), 'finding' => 'run:0', 'workspace' => $this->tuitorPacks], ['subject' => 'D', 'upload' => true]] as $arguments) {
        MollyServer::tool(MollyLesson::class, $arguments)->assertHasErrors()
            ->assertStructuredContent(fn (AssertableJson $json) => $json->where('error.code', 'INPUT_INVALID')->etc());
    }
});
