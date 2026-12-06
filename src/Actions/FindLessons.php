<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Facades\Validator;
use Sifrious\Molly\Lessons\LessonMap;
use Sifrious\Molly\Seams\InstructionPacks;
use Sifrious\Molly\Seams\PackFiles;
use Sifrious\Molly\Seams\SeamError;

/**
 * Name the Tuitor lessons for a Tarpit check, a catalogue seam or one saved finding, and check each against the
 * learner's local Tuitor packs. Reads the bundled map and, for a lesson, only the SHA-256 of each file in its pack.
 * Writes nothing and sends nothing. Tuitor owns lesson content and learning evidence; Molly records neither.
 */
final class FindLessons
{
    public const FIELDS = ['subject', 'revision', 'finding', 'workspace'];

    public function __construct(private InstructionPacks $packs, private PackFiles $files, private ProjectSeamGraph $graph) {}

    public function handle(array $input): array
    {
        $validation = Validator::make($input, [
            'subject' => ['sometimes', 'string', 'max:20', 'prohibits:finding'],
            'revision' => ['required_with:finding', 'uuid'],
            'finding' => ['required_with:revision', 'string', 'max:100'],
            'workspace' => ['required_with:finding', 'string'],
        ]);
        if ($validation->fails() || array_diff(array_keys($input), self::FIELDS) !== []) {
            throw new SeamError('INPUT_INVALID', 'Pass a subject, or a revision and a finding with their workspace, or nothing to list every entry.', 'request', self::FIELDS,
                $validation->errors()->toArray(), 'Send only the documented fields.');
        }
        $bytes = $this->files->read(dirname(__DIR__, 2), LessonMap::PATH, 'LESSON_MAP_INVALID');
        $map = $this->files->json($bytes, LessonMap::PATH);
        $problems = LessonMap::problems($map, array_column($this->packs->catalogue()['seams'], 'source_guide_id'));
        if ($problems !== []) {
            throw new SeamError('LESSON_MAP_INVALID', 'The bundled lesson map does not cover every Tarpit check and catalogue seam exactly once.', LessonMap::PATH, [], $problems,
                'Restore '.LessonMap::PATH.' from the Molly release.');
        }
        [$finding, $subjects] = match (true) {
            isset($input['finding']) => $this->finding($map, $input['workspace'], $input['revision'], $input['finding']),
            isset($input['subject']) => [null, [$this->subject($map, $input['subject'])]],
            default => [null, [...array_map(fn (string $code): array => ['tarpit', $code], LessonMap::TARPIT_CODES),
                ...array_map(fn (string $id): array => ['seam', $id], array_keys($map['seams']))]],
        };
        $root = config('molly.tuitor.packs');
        $refs = array_unique(array_merge(...array_map(fn (array $subject): array => $map[$subject[0] === 'tarpit' ? 'tarpit' : 'seams'][$subject[1]], $subjects)));
        $local = is_string($root) && $root !== '' && is_dir($root) ? $this->local($root, $refs) : null;

        return ['schema_version' => LessonMap::SCHEMA_VERSION, 'map' => ['path' => LessonMap::PATH, 'sha256' => hash('sha256', $bytes)],
            'tuitor' => ['packs' => is_string($root) ? $root : null, 'found' => $local !== null], 'finding' => $finding,
            'subjects' => array_map(fn (array $subject): array => LessonMap::subject($map, $subject[0], $subject[1], $local), $subjects)];
    }

    /** @return array{0: string, 1: string} */
    private function subject(array $map, string $subject): array
    {
        return match (true) {
            in_array($subject, LessonMap::TARPIT_CODES, true) => ['tarpit', $subject],
            isset($map['seams'][$subject]) => ['seam', $subject],
            default => throw new SeamError('LESSON_SUBJECT_UNKNOWN', 'Name a Tarpit check from A to G or a catalogue seam ID such as MME-6461.', 'subject', 'A to G or a catalogue seam ID', $subject,
                'Run molly:lesson without a subject to list every entry.'),
        };
    }

    private function finding(array $map, string $workspace, string $revision, string $key): array
    {
        $graph = $this->graph->handle($workspace, $revision);
        $finding = LessonMap::finding($graph, $key)
            ?? throw new SeamError('FINDING_UNKNOWN', 'This revision has no finding with that key.', 'finding', null, $key, 'Read the finding keys with molly:seam graph --revision.');
        if ($finding['code'] === null) {
            throw new SeamError('FINDING_CODE_INVALID', 'This finding has no Tarpit code from A to G, so Molly cannot choose a lesson for it.', 'finding', LessonMap::TARPIT_CODES, null,
                'Choose a finding whose code is A to G.');
        }
        $subjects = [['tarpit', $finding['code']]];
        if ($finding['seam'] !== null && isset($map['seams'][$finding['seam']])) {
            $subjects[] = ['seam', $finding['seam']];
        }

        return [['revision' => $revision, 'key' => $key, ...$finding, 'graph_digest' => $graph['digest']], $subjects];
    }

    /**
     * Tuitor keeps each pack version at <packs>/<pack_id>/<version>/. For each mapped pack, list the version numbers
     * present and hash the files of the mapped version. No pack file is decoded, so no lesson text can reach the result.
     *
     * @param  array<int, string>  $refs
     */
    private function local(string $root, array $refs): array
    {
        $local = ['digests' => [], 'versions' => []];
        foreach ($refs as $ref) {
            [$id, $version] = LessonMap::pack($ref);
            $versions = array_map('intval', array_filter(array_map('basename', glob($root.'/'.$id.'/*', GLOB_ONLYDIR) ?: []),
                fn (string $name): bool => preg_match('/\A[1-9][0-9]*\z/', $name) === 1));
            sort($versions);
            $local['versions'][$id] = $versions;
            if (in_array($version, $versions, true)) {
                $local['digests'][$ref] = LessonMap::packDigest($this->hashes($root.'/'.$id.'/'.$version));
            }
        }

        return $local;
    }

    /** @return array<string, string> Every regular file under the folder, as Tuitor hashes it: symbolic links are left out. */
    private function hashes(string $folder): array
    {
        $hashes = [];
        foreach (new \RecursiveIteratorIterator(new \RecursiveDirectoryIterator($folder, \FilesystemIterator::SKIP_DOTS)) as $file) {
            if ($file->isFile() && ! $file->isLink()) {
                $hashes[substr($file->getPathname(), strlen($folder) + 1)] = (string) hash_file('sha256', $file->getPathname());
            }
        }

        return $hashes;
    }
}
