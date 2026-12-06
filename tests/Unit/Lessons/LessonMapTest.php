<?php

use Sifrious\Molly\Lessons\LessonMap;
use Sifrious\Molly\Seams\SeamError;

function lessonMap(array $overrides = []): array
{
    return [
        'schema_version' => 1,
        'packs' => ['first-01@1' => str_repeat('a', 64), 'second-01@2' => str_repeat('b', 64)],
        'tarpit' => ['A' => [], 'B' => [], 'C' => [], 'D' => ['first-01@1'], 'E' => [], 'F' => [], 'G' => []],
        'seams' => ['MME-10' => ['first-01@1', 'second-01@2'], 'MME-11' => [], ...$overrides],
    ];
}

it('decodes one JSON object and refuses bad bytes, other shapes and a key repeated within one object', function () {
    $error = function (string $bytes): array {
        try {
            LessonMap::decode($bytes);
        } catch (SeamError $error) {
            return [$error->errorCode, $error->getMessage(), $error->observed, $error->affectedFile, $error->repair];
        }

        return [];
    };
    $repair = 'Restore '.LessonMap::PATH.' from the Molly release.';

    expect(LessonMap::decode(json_encode(lessonMap())))->toBe(lessonMap())
        ->and(LessonMap::decode('{"a": {"b": 1, "b\\"": [{"b": 2}, {"b": 3}]}, "c": {"b": 4}}'))->toHaveKeys(['a', 'c'])
        ->and(LessonMap::decode(' {}'))->toBe([])
        ->and($error('{"schema_version": 1,'))->toMatchArray(['LESSON_MAP_INVALID', 'LESSON_MAP_INVALID: The bundled lesson map is not valid JSON.', 2 => 'Syntax error', 3 => LessonMap::PATH, 4 => $repair])
        ->and($error("{\"a\": \"\xff\"}")[1])->toBe('LESSON_MAP_INVALID: The bundled lesson map is not valid JSON.')
        ->and($error(''))->toMatchArray([0 => 'LESSON_MAP_INVALID'])
        ->and($error('[1]'))->toMatchArray([1 => 'LESSON_MAP_INVALID: The bundled lesson map must be a JSON object.', 2 => 'array'])
        ->and($error('[]'))->toMatchArray([1 => 'LESSON_MAP_INVALID: The bundled lesson map must be a JSON object.', 2 => 'array'])
        ->and($error('"map"'))->toMatchArray([2 => 'string'])
        ->and($error('null'))->toMatchArray([2 => 'null'])
        ->and($error('{"packs": {"a@1": "x", "a@1": "x"}, "seams": {"MME-1": [], "MME-2": [], "MME-1": []}}'))
        ->toMatchArray([1 => 'LESSON_MAP_INVALID: The bundled lesson map repeats a key within one object.', 2 => ['a@1', 'MME-1']])
        ->and($error('{"a": {"b": 1, "b\\"": [{"b": 2}], "b": 3}}')[2])->toBe(['b']);
});

it('hashes a pack the way Tuitor does: sorted by byte order, two spaces, no .DS_Store', function () {
    $hashes = [
        'starter/src/main.php' => '00ABA3928CD622AD67C0F81ECD5AA8699E07F8F4908C045FE34F6A2DC0067B37',
        'a.txt' => 'b908e4daaf9d57fe9cb551a689a35c9a9e0fac85fdf11faaa0a1ba0e5efc06fd',
        'pack.json' => 'bbc69bc96a3886ae7733e83f7c35c9f79b8d7251f872e5e6520b361ebde6f121',
        'starter/.DS_Store' => str_repeat('f', 64),
        'B.txt' => 'e83189db38554920ea572093f9ad32facf682f28ccecdac085c1511735a2b492',
    ];

    expect(LessonMap::packDigest($hashes))->toBe(LESSON_FIXTURE_DIGEST)
        ->and(LessonMap::packDigest(array_reverse($hashes, true)))->toBe(LESSON_FIXTURE_DIGEST);
});

it('reports every lesson as unavailable when there is no Tuitor packs folder, and an empty entry as unmapped', function () {
    $mapped = LessonMap::subject(lessonMap(), 'seam', 'MME-10', null);

    expect($mapped['status'])->toBe('mapped')
        ->and(array_column($mapped['lessons'], 'reason'))->toBe(['TUITOR_PACKS_NOT_FOUND', 'TUITOR_PACKS_NOT_FOUND'])
        ->and($mapped['lessons'][1])->toBe(['pack_id' => 'second-01', 'version' => 2, 'checked_digest' => str_repeat('b', 64), 'installed_digest' => null,
            'availability' => 'unavailable', 'reason' => 'TUITOR_PACKS_NOT_FOUND', 'newer_versions' => [], 'command' => 'tuitor start second-01@2'])
        ->and(LessonMap::subject(lessonMap(), 'tarpit', 'A', null))->toBe(['kind' => 'tarpit', 'id' => 'A', 'status' => 'unmapped', 'reason' => null, 'lessons' => []]);
});

it('marks a withheld entry withheld with its public reason, never unmapped', function () {
    $map = [...lessonMap(), 'withheld' => ['MME-11' => 'withheld until a licence decision']];

    expect(LessonMap::subject($map, 'seam', 'MME-11', null))->toBe(['kind' => 'seam', 'id' => 'MME-11', 'status' => 'withheld', 'reason' => 'withheld until a licence decision', 'lessons' => []])
        ->and(LessonMap::subject($map, 'seam', 'MME-10', null))->toMatchArray(['status' => 'mapped', 'reason' => null])
        ->and(LessonMap::problems($map, ['MME-10', 'MME-11']))->toBe([]);
});

it('marks a lesson current only when the installed digest matches the checked one', function () {
    $local = ['digests' => ['first-01@1' => str_repeat('a', 64), 'second-01@2' => str_repeat('c', 64)], 'versions' => ['first-01' => [1, 3], 'second-01' => [2]], 'unreadable' => []];

    [$first, $second] = LessonMap::subject(lessonMap(), 'seam', 'MME-10', $local)['lessons'];
    $missing = LessonMap::subject(lessonMap(), 'tarpit', 'D', ['digests' => [], 'versions' => ['first-01' => [2]], 'unreadable' => []])['lessons'][0];
    [$unreadable, $other] = LessonMap::subject(lessonMap(), 'seam', 'MME-10', [...$local, 'unreadable' => ['first-01@1']])['lessons'];

    expect($first)->toMatchArray(['availability' => 'current', 'reason' => null, 'installed_digest' => str_repeat('a', 64), 'newer_versions' => [3]])
        ->and($second)->toMatchArray(['availability' => 'stale', 'reason' => 'PACK_DIGEST_CHANGED', 'installed_digest' => str_repeat('c', 64)])
        ->and($missing)->toMatchArray(['availability' => 'unavailable', 'reason' => 'PACK_NOT_INSTALLED', 'newer_versions' => [2]])
        ->and($unreadable)->toMatchArray(['availability' => 'unavailable', 'reason' => 'PACK_UNREADABLE'])
        ->and($other)->toBe($second);
});

it('names every gap, unknown identifier, repeated pack and unused digest in the map', function () {
    $map = lessonMap(['MME-99' => [], 'MME-11' => ['first-01@1', 'first-01@1']]);
    unset($map['seams']['MME-10'], $map['tarpit']['G']);
    $map['packs']['third-01@1'] = 'NOT-A-DIGEST';

    expect(LessonMap::problems(lessonMap(), ['MME-10', 'MME-11']))->toBe([])
        ->and(LessonMap::problems($map, ['MME-10', 'MME-11']))->toBe([
            'packs: third-01@1 needs a pack_id@version key and a lowercase SHA-256 digest.',
            'tarpit: G has no entry.',
            'seams: MME-10 has no entry.',
            'seams: MME-99 is not a known identifier.',
            'seams: MME-11 must list distinct packs from packs; an empty list means unmapped.',
            'packs: second-01@2 is not named by any entry.',
            'packs: third-01@1 is not named by any entry.',
        ])
        ->and(LessonMap::problems([...lessonMap(), 'tarpit' => [...lessonMap()['tarpit'], 'D' => ['missing-01@1']]], ['MME-10', 'MME-11']))
        ->toBe(['tarpit: D must list distinct packs from packs; an empty list means unmapped.'])
        ->and(LessonMap::problems([...lessonMap(), 'withheld' => ['MME-10' => 'mapped already', 'MME-99' => 'unknown', 'MME-11' => ' ', 'A' => 'fine']], ['MME-10', 'MME-11']))
        ->toBe([
            'withheld: MME-10 must name a Tarpit check or seam with an empty entry, and give a public reason.',
            'withheld: MME-99 must name a Tarpit check or seam with an empty entry, and give a public reason.',
            'withheld: MME-11 must name a Tarpit check or seam with an empty entry, and give a public reason.',
        ])
        ->and(LessonMap::problems([...lessonMap(), 'withheld' => ['MME-11']], ['MME-10', 'MME-11']))->toBe(['withheld must map identifiers to reasons.']);
});

it('reads a finding code, its graph reference and the seam its revision is an instance of from a seam graph', function () {
    $graph = ['coverage' => ['revision' => ['snapshot' => 'verified']], 'nodes' => [
        ['id' => 'n1', 'type' => 'revision', 'key' => 'r', 'metadata' => []],
        ['id' => 'n2', 'type' => 'pack', 'key' => 'laravel-framework/controllers', 'metadata' => []],
        ['id' => 'n3', 'type' => 'seam', 'key' => 'MME-6433', 'metadata' => []],
        ['id' => 'n4', 'type' => 'finding', 'key' => 'run:0', 'metadata' => ['code' => 'D', 'reference' => 'rejected', 'reason' => 'line_invalid']],
    ], 'edges' => [
        ['relation' => 'instance_of', 'from' => 'n1', 'to' => 'n2'],
        ['relation' => 'implements', 'from' => 'n2', 'to' => 'n3'],
    ]];
    $rejected = [...$graph, 'coverage' => ['revision' => ['snapshot' => 'rejected']], 'edges' => []];

    expect(LessonMap::finding($graph, 'run:0'))->toBe(['code' => 'D', 'seam' => 'MME-6433', 'reference' => 'rejected', 'reason' => 'line_invalid', 'snapshot' => 'verified'])
        ->and(LessonMap::finding($rejected, 'run:0'))->toBe(['code' => 'D', 'seam' => null, 'reference' => 'rejected', 'reason' => 'line_invalid', 'snapshot' => 'rejected'])
        ->and(fn () => LessonMap::finding($graph, 'run:1'))->toThrow(SeamError::class, 'FINDING_UNKNOWN');
});

it('chooses the finding code and its mapped seam, one named subject, or every entry in map order', function () {
    $finding = fn (?string $code, ?string $seam): array => ['code' => $code, 'seam' => $seam];

    expect(LessonMap::subjects(lessonMap(), null, $finding('D', 'MME-10')))->toBe([['tarpit', 'D'], ['seam', 'MME-10']])
        ->and(LessonMap::subjects(lessonMap(), null, $finding('D', null)))->toBe([['tarpit', 'D']])
        ->and(LessonMap::subjects(lessonMap(), null, $finding('D', 'MME-404')))->toBe([['tarpit', 'D']])
        ->and(LessonMap::subjects(lessonMap(), 'G', null))->toBe([['tarpit', 'G']])
        ->and(LessonMap::subjects(lessonMap(), 'MME-11', null))->toBe([['seam', 'MME-11']])
        ->and(LessonMap::subjects(lessonMap(), null, null))->toBe([...array_map(fn (string $code): array => ['tarpit', $code], LessonMap::TARPIT_CODES), ['seam', 'MME-10'], ['seam', 'MME-11']])
        ->and(fn () => LessonMap::subjects(lessonMap(), null, $finding(null, 'MME-10')))->toThrow(SeamError::class, 'FINDING_CODE_INVALID')
        ->and(fn () => LessonMap::subjects(lessonMap(), 'MME-404', null))->toThrow(SeamError::class, 'LESSON_SUBJECT_UNKNOWN')
        ->and(fn () => LessonMap::subjects(lessonMap(), 'd', null))->toThrow(SeamError::class, 'LESSON_SUBJECT_UNKNOWN');
});

it('names each pack the chosen subjects need once', function () {
    expect(LessonMap::refs(lessonMap(), [['tarpit', 'D'], ['seam', 'MME-10'], ['seam', 'MME-11']]))->toBe(['first-01@1', 'second-01@2'])
        ->and(LessonMap::refs(lessonMap(), [['tarpit', 'A']]))->toBe([])
        ->and(LessonMap::refs(lessonMap(), []))->toBe([]);
});
