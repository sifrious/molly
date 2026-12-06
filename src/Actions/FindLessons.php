<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Facades\Validator;
use Sifrious\Molly\Lessons\LessonMap;
use Sifrious\Molly\Models\SeamRevision;
use Sifrious\Molly\Seams\InstructionPacks;
use Sifrious\Molly\Seams\PackFiles;
use Sifrious\Molly\Seams\SeamError;

/**
 * Name the Tuitor lessons for a Tarpit check, a catalogue seam or one saved finding, and check each against the
 * learner's local Tuitor packs. Reads the bundled map, the seam graph for a finding and, for a lesson, only the
 * SHA-256 of each file in its pack; LessonMap makes every choice. Writes nothing and sends nothing. Tuitor owns
 * lesson content and learning evidence; Molly records neither.
 */
final class FindLessons
{
    public const FIELDS = ['subject', 'revision', 'finding', 'workspace'];

    /** @param  ?string  $map  The lesson map file; null reads the bundled resources/tuitor/lessons.json. */
    public function __construct(private InstructionPacks $packs, private PackFiles $files, private ProjectSeamGraph $graph, private ?string $map = null) {}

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
        $path = $this->map ?? dirname(__DIR__, 2).'/'.LessonMap::PATH;
        try {
            $bytes = $this->files->read(dirname($path), basename($path));
        } catch (\RuntimeException) {
            // PackFiles names instruction packs and their repair; the map is neither.
            throw new SeamError('LESSON_MAP_INVALID', 'The bundled lesson map is missing or unreadable.', LessonMap::PATH, null, null,
                'Restore '.LessonMap::PATH.' from the Molly release.');
        }
        $map = LessonMap::decode($bytes);
        $problems = LessonMap::problems($map, array_column($this->packs->catalogue()['seams'], 'source_guide_id'));
        if ($problems !== []) {
            throw new SeamError('LESSON_MAP_INVALID', 'The bundled lesson map does not cover every Tarpit check and catalogue seam exactly once.', LessonMap::PATH, [], $problems,
                'Restore '.LessonMap::PATH.' from the Molly release.');
        }
        $finding = isset($input['finding']) ? $this->finding($input['workspace'], $input['revision'], $input['finding']) : null;
        $subjects = LessonMap::subjects($map, $input['subject'] ?? null, $finding);
        $root = config('molly.tuitor.packs');
        $local = is_string($root) && $root !== '' && is_dir($root) ? $this->local($root, LessonMap::refs($map, $subjects)) : null;

        return ['schema_version' => LessonMap::SCHEMA_VERSION, 'map' => ['path' => LessonMap::PATH, 'sha256' => hash('sha256', $bytes)],
            'tuitor' => ['packs' => is_string($root) ? $root : null, 'found' => $local !== null], 'finding' => $finding,
            'subjects' => array_map(fn (array $subject): array => LessonMap::subject($map, $subject[0], $subject[1], $local), $subjects)];
    }

    /** The finding's code, seam, graph reference and snapshot state, without its problem text, file or line. */
    private function finding(string $workspace, string $revision, string $key): array
    {
        if (! SeamRevision::whereKey($revision)->exists()) {
            throw new SeamError('REVISION_UNKNOWN', 'No saved seam revision has this ID.', 'revision', null, $revision,
                'Pass the revision ID that molly:seam plan returned for this workspace.');
        }
        $graph = $this->graph->handle($workspace, $revision);

        return ['revision' => $revision, 'key' => $key, ...LessonMap::finding($graph, $key), 'graph_digest' => $graph['digest']];
    }

    /**
     * Tuitor keeps each pack version at <packs>/<pack_id>/<version>/. For each mapped pack, list the version numbers
     * present and hash the files of the mapped version. A pack Molly cannot read is listed under unreadable and the
     * others are still checked. No pack file is decoded, so no lesson text can reach the result.
     *
     * @param  list<string>  $refs
     */
    private function local(string $root, array $refs): array
    {
        $local = ['digests' => [], 'versions' => [], 'unreadable' => []];
        foreach ($refs as $ref) {
            [$id, $version] = LessonMap::pack($ref);
            try {
                $local['versions'][$id] = $versions = $this->versions($root, $id);
                if (in_array($version, $versions, true)) {
                    $local['digests'][$ref] = LessonMap::packDigest($this->hashes($root.'/'.$id.'/'.$version));
                }
            } catch (\RuntimeException|\ErrorException) {
                // RuntimeException covers the directory iterator's UnexpectedValueException; ErrorException is a warning Laravel converted.
                $local['unreadable'][] = $ref;
            }
        }

        return $local;
    }

    /** @return list<int> The version folders the packs folder holds for one pack, in order. Throws when Molly cannot list them. */
    private function versions(string $root, string $id): array
    {
        $this->readable($root);
        if (! is_dir($root.'/'.$id)) {
            return [];
        }
        $this->readable($root.'/'.$id);
        $versions = array_map('intval', array_filter(array_map('basename', glob($root.'/'.$id.'/*', GLOB_ONLYDIR) ?: []),
            fn (string $name): bool => preg_match('/\A[1-9][0-9]*\z/', $name) === 1));
        sort($versions);

        return $versions;
    }

    /** @return array<string, string> Every regular file under the folder, as Tuitor hashes it: symbolic links are left out. */
    private function hashes(string $folder): array
    {
        $this->readable($folder);
        $hashes = [];
        foreach (new \RecursiveIteratorIterator(new \RecursiveDirectoryIterator($folder, \FilesystemIterator::SKIP_DOTS)) as $file) {
            if ($file->isFile() && ! $file->isLink()) {
                $this->readable($file->getPathname());
                $hashes[substr($file->getPathname(), strlen($folder) + 1)] = hash_file('sha256', $file->getPathname()) ?: throw new \RuntimeException('Unreadable file.');
            }
        }

        return $hashes;
    }

    /** Checking a folder or file first keeps PHP's own permission warning out of the output. */
    private function readable(string $path): void
    {
        if (! is_readable($path) || (is_dir($path) && ! is_executable($path))) {
            throw new \RuntimeException('Unreadable folder.');
        }
    }
}
