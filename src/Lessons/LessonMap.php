<?php

namespace Sifrious\Molly\Lessons;

use Sifrious\Molly\Seams\SeamError;

/**
 * Decide which Tarpit checks and seams a request is about, which Tuitor lessons the bundled map names for them, and
 * whether the learner's local copy of each lesson's pack is still the version Molly checked. The caller reads the map,
 * the catalogue, the seam graph and the pack files. The map holds pack references and digests only: no lesson text,
 * concept, standard, hint or answer.
 */
final class LessonMap
{
    public const SCHEMA_VERSION = 1;

    public const PATH = 'resources/tuitor/lessons.json';

    public const TARPIT_CODES = ['A', 'B', 'C', 'D', 'E', 'F', 'G'];

    private const PACK = '/\A([a-z][a-z0-9-]*)@([1-9][0-9]*)\z/';

    private const IGNORED_FILE = '.DS_Store';

    /**
     * The map as an array, or LESSON_MAP_INVALID when the bytes are not one JSON object or an object repeats a key.
     * json_decode keeps only the last of two equal keys, so a repeated entry or digest would pass problems() unseen.
     */
    public static function decode(string $bytes): array
    {
        try {
            $map = json_decode($bytes, true, 64, JSON_THROW_ON_ERROR);
        } catch (\JsonException $exception) {
            throw self::invalid('is not valid JSON.', $exception->getMessage());
        }
        if (! is_array($map) || ! str_starts_with(ltrim($bytes), '{')) {
            throw self::invalid('must be a JSON object.', get_debug_type($map));
        }
        $repeated = self::repeatedKeys($bytes);
        if ($repeated !== []) {
            throw self::invalid('repeats a key within one object.', $repeated);
        }

        return $map;
    }

    /**
     * Everything that would let an identifier resolve to no entry, or a lesson to a pack the map has no digest for.
     * An empty list means every Tarpit code and every catalogue seam has exactly one entry, mapped or unmapped, and
     * every withheld identifier has an empty entry and a public reason.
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
        $used = $all = [];
        foreach (['tarpit' => self::TARPIT_CODES, 'seams' => $seamIds] as $section => $expected) {
            $entries = is_array($map[$section] ?? null) ? $map[$section] : [];
            $all += $entries;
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
        $withheld = $map['withheld'] ?? [];
        if (! is_array($withheld) || ($withheld !== [] && array_is_list($withheld))) {
            $problems[] = 'withheld must map identifiers to reasons.';
            $withheld = [];
        }
        foreach ($withheld as $id => $reason) {
            if (($all[$id] ?? null) !== [] || ! is_string($reason) || trim($reason) === '') {
                $problems[] = "withheld: {$id} must name a Tarpit check or seam with an empty entry, and give a public reason.";
            }
        }

        return $problems;
    }

    /**
     * The Tarpit checks and seams one request is about: a finding's code and the seam its revision implements, or one
     * named subject, or with neither every Tarpit check and then every seam in map order.
     *
     * @param  ?array{code: ?string, seam: ?string}  $finding  From finding().
     * @return list<array{0: 'tarpit'|'seam', 1: string}>
     */
    public static function subjects(array $map, ?string $subject, ?array $finding): array
    {
        if ($finding !== null) {
            if ($finding['code'] === null) {
                throw new SeamError('FINDING_CODE_INVALID', 'This finding has no Tarpit code from A to G, so Molly cannot choose a lesson for it.', 'finding',
                    self::TARPIT_CODES, null, 'Choose a finding whose code is A to G.');
            }

            return [['tarpit', $finding['code']], ...($finding['seam'] !== null && isset($map['seams'][$finding['seam']]) ? [['seam', $finding['seam']]] : [])];
        }
        if ($subject !== null) {
            return [match (true) {
                in_array($subject, self::TARPIT_CODES, true) => ['tarpit', $subject],
                isset($map['seams'][$subject]) => ['seam', $subject],
                default => throw new SeamError('LESSON_SUBJECT_UNKNOWN', 'Name a Tarpit check from A to G or a catalogue seam ID such as MME-6461.', 'subject',
                    'A to G or a catalogue seam ID', $subject, 'Run molly:lesson without a subject to list every entry.'),
            }];
        }

        return [...array_map(fn (string $code): array => ['tarpit', $code], self::TARPIT_CODES), ...array_map(fn (string $id): array => ['seam', $id], array_keys($map['seams']))];
    }

    /**
     * The pack references the subjects' lessons name, each once, so the caller hashes each pack version once.
     *
     * @param  list<array{0: 'tarpit'|'seam', 1: string}>  $subjects
     * @return list<string>
     */
    public static function refs(array $map, array $subjects): array
    {
        return array_values(array_unique(array_merge([], ...array_map(fn (array $subject): array => $map[$subject[0] === 'tarpit' ? 'tarpit' : 'seams'][$subject[1]], $subjects))));
    }

    /**
     * One Tarpit check or seam with each mapped lesson and its local state. A withheld entry has a lesson Molly does not
     * name yet; reason says why. An unmapped entry has none.
     *
     * @param  'tarpit'|'seam'  $kind
     * @param  ?array{digests: array<string, string>, versions: array<string, list<int>>, unreadable: list<string>}  $local  The digest of each mapped pack version the Tuitor packs folder holds, every version number it holds per pack, and the pack references Molly could not read there; null when there is no such folder.
     */
    public static function subject(array $map, string $kind, string $id, ?array $local): array
    {
        $refs = $map[$kind === 'tarpit' ? 'tarpit' : 'seams'][$id];
        $withheld = $map['withheld'][$id] ?? null;

        return ['kind' => $kind, 'id' => $id, 'status' => match (true) {
            $refs !== [] => 'mapped',
            $withheld !== null => 'withheld',
            default => 'unmapped',
        }, 'reason' => $withheld, 'lessons' => array_map(fn (string $ref): array => self::lesson($ref, $map['packs'][$ref], $local), $refs)];
    }

    /**
     * The Tarpit code of one finding in a seam graph, and the catalogue seam its revision is an instance of. A rejected
     * snapshot projects no instance_of edge, so its seam is null and snapshot says why.
     *
     * @return array{code: ?string, seam: ?string, reference: ?string, reason: ?string, snapshot: ?string}
     */
    public static function finding(array $graph, string $key): array
    {
        $nodes = array_column($graph['nodes'], null, 'id');
        $finding = current(array_filter($nodes, fn (array $node): bool => $node['type'] === 'finding' && $node['key'] === $key));
        if ($finding === false) {
            throw new SeamError('FINDING_UNKNOWN', 'This revision has no finding with that key.', 'finding', null, $key, 'Read the finding keys with molly:seam graph --revision.');
        }
        $packs = array_column(array_filter($graph['edges'], fn (array $edge): bool => $edge['relation'] === 'instance_of'), 'to');
        $seams = array_values(array_filter($graph['edges'], fn (array $edge): bool => $edge['relation'] === 'implements' && in_array($edge['from'], $packs, true)));

        return ['code' => $finding['metadata']['code'], 'seam' => $seams === [] ? null : $nodes[$seams[0]['to']]['key'],
            'reference' => $finding['metadata']['reference'], 'reason' => $finding['metadata']['reason'], 'snapshot' => $graph['coverage']['revision']['snapshot'] ?? null];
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

    private static function invalid(string $problem, mixed $observed): SeamError
    {
        return new SeamError('LESSON_MAP_INVALID', 'The bundled lesson map '.$problem, self::PATH, null, $observed, 'Restore '.self::PATH.' from the Molly release.');
    }

    /**
     * Every key that appears twice in one object of valid JSON text. A key is a string token followed by a colon; each
     * object or array opens a new set of keys, so equal keys in different objects do not count.
     *
     * @return list<string>
     */
    private static function repeatedKeys(string $json): array
    {
        preg_match_all('/"(?:[^"\\\\]|\\\\.)*"|[{}\[\]:]/', $json, $match);
        $tokens = $match[0];
        $open = $repeated = [];
        foreach ($tokens as $position => $token) {
            if ($token === '{' || $token === '[') {
                $open[] = [];
            } elseif ($token === '}' || $token === ']') {
                array_pop($open);
            } elseif (($tokens[$position + 1] ?? null) === ':') {
                $key = json_decode($token);
                if (isset($open[array_key_last($open)][$key])) {
                    $repeated[] = $key;
                }
                $open[array_key_last($open)][$key] = true;
            }
        }

        return $repeated;
    }

    private static function lesson(string $ref, string $checked, ?array $local): array
    {
        [$id, $version] = self::pack($ref);
        $installed = $local['digests'][$ref] ?? null;
        [$availability, $reason] = match (true) {
            $local === null => ['unavailable', 'TUITOR_PACKS_NOT_FOUND'],
            in_array($ref, $local['unreadable'], true) => ['unavailable', 'PACK_UNREADABLE'],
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
