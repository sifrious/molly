<?php

namespace Sifrious\Molly\Phone;

use Symfony\Component\Finder\Finder;

final class Mapping
{
    public const array LEVELS = ['atom', 'molecule', 'organism', 'template', 'panel', 'page'];

    /** @return array<string, array<string, mixed>> */
    public static function rows(): array
    {
        $rows = [];
        foreach (Finder::create()->files()->in(self::root('phone/mapping'))->name('*.php')->sortByName() as $file) {
            foreach (require $file->getPathname() as $component => $row) {
                $rows[$component] = $row + ['component' => $component, 'group' => $file->getBasename('.php'), 'native' => null, 'differs' => null, 'reason' => null, 'left_out' => []];
            }
        }

        return $rows;
    }

    /**
     * Every component Molly draws: Blade views, React components, and the Bloom plugin's SwiftUI views.
     *
     * @return list<string>
     */
    public static function components(): array
    {
        return [...self::blade(), ...self::react(), ...self::swift()];
    }

    public static function story(string $record): ?array
    {
        $path = self::root('phone/stories/'.str_replace('.', '/', substr($record::PARTIAL, strlen('molly::phone.'))).'.php');

        return is_file($path) ? require $path : null;
    }

    public static function source(string $component): ?string
    {
        [$kind, $name] = explode(':', $component, 2);

        return $kind === 'blade' ? file_get_contents(self::root('views/'.str_replace('.', '/', $name).'.blade.php')) : null;
    }

    public static function root(string $path = ''): string
    {
        return dirname(__DIR__, 2).'/resources/'.$path;
    }

    private static function blade(): array
    {
        $found = [];
        foreach (Finder::create()->files()->in(self::root('views'))->exclude('phone')->name('*.blade.php')->sortByName() as $file) {
            $found[] = 'blade:'.str_replace('/', '.', substr($file->getRelativePathname(), 0, -strlen('.blade.php')));
        }

        return $found;
    }

    private static function react(): array
    {
        $found = [];
        foreach (Finder::create()->files()->in(self::root('js'))->name('*.jsx')->notName('app.jsx')->sortByName() as $file) {
            $where = str_replace(['Pages/', '/'], ['', '.'], substr($file->getRelativePathname(), 0, -strlen('.jsx')));
            preg_match_all('/^(?:export (?:default )?)?function ([A-Z]\w*)\(/m', $file->getContents(), $names);
            foreach ($names[1] as $name) {
                $found[] = "react:{$where}.{$name}";
            }
        }

        return $found;
    }

    private static function swift(): array
    {
        $views = dirname(__DIR__, 2).'/bloom-plugin/Surfaces/Sources';
        if (! is_dir($views)) {
            return [];
        }
        $found = [];
        foreach (Finder::create()->files()->in($views)->name('*.swift')->sortByName() as $file) {
            preg_match_all('/struct (\w+)(?:<[^>]*>)?: View\b/', $file->getContents(), $names);
            foreach ($names[1] as $name) {
                $found[] = 'swift:'.$file->getBasename('.swift').'.'.$name;
            }
        }

        return $found;
    }
}
