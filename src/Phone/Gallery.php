<?php

namespace Sifrious\Molly\Phone;

use Illuminate\Support\Facades\Blade;
use Illuminate\Support\HtmlString;
use Throwable;

final class Gallery
{
    public const array GROUPS = ['base' => 'Base components', 'runs' => 'Tasks and runs', 'work' => 'Status and needs you', 'tickets' => 'Tickets', 'plans' => 'Plans, learning and the loop', 'bloom' => 'Bloom screens on the Mac'];

    public function __construct(private Audit $audit) {}

    /** @return array<string, string> */
    public function groups(): array
    {
        $counts = array_count_values(array_column(Mapping::rows(), 'group'));

        return array_map(fn (string $group): string => self::GROUPS[$group].' ('.($counts[$group] ?? 0).')', array_combine(array_keys(self::GROUPS), array_keys(self::GROUPS)));
    }

    /** @return array{all: int, twins: int, mac: int, none: int} */
    public function counts(): array
    {
        $rows = Mapping::rows();
        $without = array_filter($rows, fn (array $row): bool => $row['native'] === null);
        $mac = count(array_filter(array_keys($without), fn (string $component): bool => str_starts_with($component, 'swift:')));

        return ['all' => count($rows), 'twins' => count($rows) - count($without), 'mac' => $mac, 'none' => count($without) - $mac];
    }

    /** @return array<string, array<string, mixed>> */
    public function rows(string $group): array
    {
        return array_filter(Mapping::rows(), fn (array $row): bool => $row['group'] === $group);
    }

    /** @return array<string, mixed> */
    public function component(array $row): array
    {
        $story = $row['native'] === null ? null : Mapping::story($row['native']);

        return $row + [
            'about' => $story['about'] ?? null,
            'partial' => $row['native'] === null ? null : 'resources/views/'.str_replace(['molly::', '.'], ['', '/'], $row['native']::PARTIAL).'.blade.php',
            'variants' => array_map($this->variant(...), $story['variants'] ?? []),
        ];
    }

    private function variant(array $variant): array
    {
        return ['native' => new HtmlString(Html::nodes($this->audit->tree($variant['native']))), ...$this->web($variant['web'])];
    }

    private function web(?string $blade): array
    {
        if ($blade === null) {
            return ['web' => null, 'missing' => 'The web version reads saved work or is a whole page, so it is not drawn here.'];
        }
        try {
            return ['web' => new HtmlString(Blade::render($blade)), 'missing' => null];
        } catch (Throwable $exception) {
            return ['web' => null, 'missing' => 'The web version could not be drawn: '.str($exception->getMessage())->before(' (View:')->limit(200)];
        }
    }
}
