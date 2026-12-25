<?php

namespace Sifrious\Molly\Phone\Runs;

use Sifrious\Molly\Phone\Base\Bullets;
use Sifrious\Molly\Phone\Base\Code;
use Sifrious\Molly\Phone\Base\Facts;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\ViewData;

final readonly class Probe
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.runs.probe';

    private const array COMMANDS = ['c1' => 'clever:owned-diff', 'c2' => 'clever:welds', 'c3' => 'clever:lonely-files', 'c4' => 'clever:hotspots'];

    public Plate $content;

    public function __construct(string $key, array $before = [], array $after = [])
    {
        $probe = $after ?: $before;
        $name = $probe['name'] ?? $key;
        $sides = ['Before' => $before, 'After' => $after];
        $measured = array_filter(
            array_keys(($before['metrics'] ?? []) + ($after['metrics'] ?? [])),
            fn (string $metric) => is_scalar($before['metrics'][$metric] ?? null) || is_scalar($after['metrics'][$metric] ?? null),
        );
        $caveats = array_unique([...$before['caveats'] ?? [], ...$after['caveats'] ?? []]);

        $this->content = new Plate($name, [
            ($probe['headline'] ?? '') ?: null,
            new Rows([
                new Row(new Line('Status', 'STRONG'), array_map(fn (array $side) => $side['status'] ?? 'Not run', $sides)),
                ...array_map(fn (string $metric) => new Row(
                    new Line(ucfirst(str_replace('_', ' ', $metric)), 'STRONG'),
                    array_map(fn (array $side) => self::value($side['metrics'][$metric] ?? null), $sides),
                ), $measured),
            ], $name.' before and after'),
            $measured === [] ? 'No numeric or text measurements recorded.' : null,
            array_map(self::remarks(...), array_keys($sides), $sides),
            $caveats === [] ? null : [new Line('Limitations', 'SUBHEADING'), new Bullets($caveats)],
            isset(self::COMMANDS[$key]) ? new Facts(['Command' => new Line('php artisan '.self::COMMANDS[$key], 'MONO')]) : null,
            new Fold('Scope and manual verification', array_map(self::scope(...), array_keys($sides), $sides)),
            new Fold('Full measurement data as JSON', new Code(json_encode(['before' => $before, 'after' => $after], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE))),
        ]);
    }

    private static function value(mixed $value): string
    {
        return match (true) {
            is_bool($value) => $value ? 'Yes' : 'No',
            is_scalar($value) => (string) $value,
            default => 'Not measured',
        };
    }

    private static function remarks(string $label, array $side): array
    {
        $word = ($side['status'] ?? null) === 'error' ? 'error' : 'skipped';

        return [
            empty($side['skip_reason']) ? null : "{$label} {$word}: {$side['skip_reason']}",
            ...array_map(fn (string $warning) => "{$label} warning: {$warning}", $side['warnings'] ?? []),
        ];
    }

    private static function scope(string $label, array $side): array
    {
        return $side === [] ? [] : [
            new Line($label, 'SUBHEADING'),
            $side['prints'] ?? null,
            empty($side['hand_verify']) ? null : new Code($side['hand_verify']),
            empty($side['notes']) ? null : new Bullets($side['notes']),
        ];
    }
}
