<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Illuminate\Testing\Fluent\AssertableJson;
use Sifrious\Molly\Actions\CreatePlan;
use Sifrious\Molly\Actions\CreateSeamPlan;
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
    config(['molly.tuitor.packs' => $this->tuitorPacks]);
});

afterEach(fn () => File::deleteDirectory($this->tuitorPacks));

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

function lessonMcp(array $arguments): array
{
    $structured = null;
    MollyServer::tool(MollyLesson::class, $arguments)->assertOk()
        ->assertStructuredContent(function (AssertableJson $json) use (&$structured) {
            $structured = $json->toArray();

            return $json->etc();
        });

    return $structured;
}

it('gives every Tarpit check and every catalogue seam exactly one entry in the bundled map', function () {
    $text = File::get(dirname(__DIR__, 2).'/'.LessonMap::PATH);
    $ids = array_column(json_decode(File::get(dirname(__DIR__, 2).'/resources/seams/catalogue.json'), true, flags: JSON_THROW_ON_ERROR)['seams'], 'source_guide_id');
    // json_decode keeps the last of two equal keys, so count the keys in the text.
    preg_match_all('/^\s*"(MME-\d+|[A-G])"\s*:/m', $text, $keys);

    expect(LessonMap::problems(json_decode($text, true, flags: JSON_THROW_ON_ERROR), $ids))->toBe([])
        ->and($ids)->toHaveCount(155)
        ->and($keys[1])->toBe([...LessonMap::TARPIT_CODES, ...$ids]);
});

it('says plainly that Tuitor is absent, lists the lesson as unavailable, and exits successfully', function () {
    $result = lessonCli(['subject' => 'D']);

    expect($result)->toMatchArray(['schema_version' => 1, 'tuitor' => ['packs' => $this->tuitorPacks, 'found' => false], 'finding' => null])
        ->and($result['map'])->toBe(['path' => LessonMap::PATH, 'sha256' => hash_file('sha256', dirname(__DIR__, 2).'/'.LessonMap::PATH)])
        ->and($result['subjects'])->toHaveCount(1)
        ->and($result['subjects'][0])->toMatchArray(['kind' => 'tarpit', 'id' => 'D', 'status' => 'mapped'])
        ->and($result['subjects'][0]['lessons'][0])->toMatchArray(['pack_id' => 'design-patterns-03', 'version' => 1, 'installed_digest' => null,
            'availability' => 'unavailable', 'reason' => 'TUITOR_PACKS_NOT_FOUND', 'command' => 'tuitor start design-patterns-03@1'])
        ->and(lessonCli(['subject' => 'A'])['subjects'][0])->toBe(['kind' => 'tarpit', 'id' => 'A', 'status' => 'unmapped', 'lessons' => []]);

    expect(Artisan::call('molly:lesson', ['subject' => 'D']))->toBe(0)
        ->and(Artisan::output())->toContain('No Tuitor packs folder at '.$this->tuitorPacks)->toContain('A passing Molly check is not mastery.');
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

it('reports a broken lesson map with its own code and repair, not an instruction pack error', function () {
    // PackFiles is final, so the bundled map itself is broken for this test and restored whatever happens.
    $path = dirname(__DIR__, 2).'/'.LessonMap::PATH;
    $bytes = File::get($path);
    try {
        File::put($path, '{"schema_version": 1,');
        $error = lessonCli(['subject' => 'D'], 1)['error'];
    } finally {
        File::put($path, $bytes);
    }

    expect($error)->toMatchArray(['code' => 'LESSON_MAP_INVALID', 'file' => LessonMap::PATH, 'next_action' => 'Restore '.LessonMap::PATH.' from the Molly release.']);
});

it('refuses an unknown subject and a subject mixed with a finding', function () {
    expect(lessonCli(['subject' => 'MME-1'], 1)['error'])->toMatchArray(['code' => 'LESSON_SUBJECT_UNKNOWN', 'observed' => 'MME-1']);

    foreach ([['subject' => 'D', 'revision' => (string) Str::uuid(), 'finding' => 'run:0', 'workspace' => $this->tuitorPacks], ['subject' => 'D', 'upload' => true]] as $arguments) {
        MollyServer::tool(MollyLesson::class, $arguments)->assertHasErrors()
            ->assertStructuredContent(fn (AssertableJson $json) => $json->where('error.code', 'INPUT_INVALID')->etc());
    }
});
