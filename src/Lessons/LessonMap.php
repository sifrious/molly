<?php

namespace Sifrious\Molly\Lessons;

/**
 * Decide which Tuitor lessons the bundled map names for a Tarpit check or a catalogue seam, and whether the learner's
 * local copy of each lesson's pack is still the version Molly checked. The caller reads the map, the catalogue and
 * the pack files. The map holds pack references and digests only: no lesson text, concept, standard, hint or answer.
 */
final class LessonMap
{
    public const SCHEMA_VERSION = 1;

    public const PATH = 'resources/tuitor/lessons.json';

    public const TARPIT_CODES = ['A', 'B', 'C', 'D', 'E', 'F', 'G'];

    private const PACK = '/\A([a-z][a-z0-9-]*)@([1-9][0-9]*)\z/';

    private const IGNORED_FILE = '.DS_Store';

    /**
     * Everything that would let an identifier resolve to no entry, or a lesson to a pack the map has no digest for.
     * An empty list means every Tarpit code and every catalogue seam has exactly one entry, mapped or unmapped.
     *
     * @param  list<string>  $seamIds  The catalogue's source_guide_id values.
     * @return list<string>
     */
    public static function problems(array $map, array $seamIds): array
    {
        $problems = ($map['schema_version'] ?? null) === self::SCHEMA_VERSION ? [] : ['schema_version must be '.self::SCHEMA_VERSION.'.'];
        $packs = is_array($map['packs'] ?? null) ? $map['packs'] : [];
        foreach ($packs as $ref => $digest) {
            if (preg_match(self::PACK, (string) $ref) !== 1 || ! is_string($digest) || preg_match('/\A[a-f0-9]{64}\z/', $digest) !== 1) {
                $problems[] = "packs: {$ref} needs a pack_id@version key and a lowercase SHA-256 digest.";
            }
        }
        $used = [];
        foreach (['tarpit' => self::TARPIT_CODES, 'seams' => $seamIds] as $section => $expected) {
            $entries = is_array($map[$section] ?? null) ? $map[$section] : [];
            $ids = array_map('strval', array_keys($entries));
            foreach (array_diff($expected, $ids) as $id) {
                $problems[] = "{$section}: {$id} has no entry.";
            }
            foreach (array_diff($ids, $expected) as $id) {
                $problems[] = "{$section}: {$id} is not a known identifier.";
            }
            foreach ($entries as $id => $refs) {
                if (! is_array($refs) || ! array_is_list($refs) || count($refs) !== count(array_unique(array_map('strval', $refs)))
                    || array_filter($refs, fn (mixed $ref): bool => ! is_string($ref) || ! isset($packs[$ref])) !== []) {
                    $problems[] = "{$section}: {$id} must list distinct packs from packs; an empty list means unmapped.";

                    continue;
                }
                $used += array_fill_keys($refs, true);
            }
        }
        foreach (array_keys(array_diff_key($packs, $used)) as $ref) {
            $problems[] = "packs: {$ref} is not named by any entry.";
        }

        return $problems;
    }

    /**
     * One Tarpit check or seam with each mapped lesson and its local state.
     *
     * @param  'tarpit'|'seam'  $kind
     * @param  ?array{digests: array<string, string>, versions: array<string, list<int>>}  $local  The digest of each mapped pack version the Tuitor packs folder holds, and every version number it holds per pack, or null when there is no such folder.
     */
    public static function subject(array $map, string $kind, string $id, ?array $local): array
    {
        $refs = $map[$kind === 'tarpit' ? 'tarpit' : 'seams'][$id];

        return ['kind' => $kind, 'id' => $id, 'status' => $refs === [] ? 'unmapped' : 'mapped',
            'lessons' => array_map(fn (string $ref): array => self::lesson($ref, $map['packs'][$ref], $local), $refs)];
    }

    /**
     * The Tarpit code of one finding in a seam graph, and the catalogue seam its revision is an instance of.
     *
     * @return ?array{code: ?string, seam: ?string, reference: ?string} Null when the graph has no finding with this key.
     */
    public static function finding(array $graph, string $key): ?array
    {
        $nodes = array_column($graph['nodes'], null, 'id');
        $finding = current(array_filter($nodes, fn (array $node): bool => $node['type'] === 'finding' && $node['key'] === $key));
        if ($finding === false) {
            return null;
        }
        $packs = array_column(array_filter($graph['edges'], fn (array $edge): bool => $edge['relation'] === 'instance_of'), 'to');
        $seams = array_values(array_filter($graph['edges'], fn (array $edge): bool => $edge['relation'] === 'implements' && in_array($edge['from'], $packs, true)));

        return ['code' => $finding['metadata']['code'], 'seam' => $seams === [] ? null : $nodes[$seams[0]['to']]['key'], 'reference' => $finding['metadata']['reference']];
    }

    /**
     * Tuitor's pack digest: SHA-256 over one "<sha256>  <path>\n" line per file, sorted by path in byte order, with .DS_Store left out.
     *
     * @param  array<string, string>  $hashes  Each file's path relative to the pack version folder, with its SHA-256.
     */
    public static function packDigest(array $hashes): string
    {
        $paths = array_values(array_filter(array_map('strval', array_keys($hashes)), fn (string $path): bool => basename($path) !== self::IGNORED_FILE));
        usort($paths, 'strcmp');

        return hash('sha256', implode('', array_map(fn (string $path): string => strtolower($hashes[$path])."  {$path}\n", $paths)));
    }

    /** @return array{0: string, 1: int} The pack ID and version of a pack_id@version reference. */
    public static function pack(string $ref): array
    {
        preg_match(self::PACK, $ref, $match);

        return [$match[1], (int) $match[2]];
    }

    private static function lesson(string $ref, string $checked, ?array $local): array
    {
        [$id, $version] = self::pack($ref);
        $installed = $local['digests'][$ref] ?? null;
        [$availability, $reason] = match (true) {
            $local === null => ['unavailable', 'TUITOR_PACKS_NOT_FOUND'],
            $installed === null => ['unavailable', 'PACK_NOT_INSTALLED'],
            $installed !== $checked => ['stale', 'PACK_DIGEST_CHANGED'],
            default => ['current', null],
        };

        return ['pack_id' => $id, 'version' => $version, 'checked_digest' => $checked, 'installed_digest' => $installed,
            'availability' => $availability, 'reason' => $reason,
            'newer_versions' => array_values(array_filter($local['versions'][$id] ?? [], fn (int $other): bool => $other > $version)),
            'command' => 'tuitor start '.$ref];
    }
}
