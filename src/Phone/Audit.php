<?php

namespace Sifrious\Molly\Phone;

use Throwable;

final class Audit
{
    public function __construct(private Renderer $renderer) {}

    public function problems(array $row): array
    {
        if ($row['native'] === null) {
            return ($row['reason'] ?? '') === '' ? ['has no twin and no reason'] : [];
        }
        $record = $row['native'];
        if (! class_exists($record)) {
            return ["names {$record}, which does not exist"];
        }
        if (! view()->exists($record::PARTIAL)) {
            return ['has no partial at '.$record::PARTIAL];
        }
        $story = Mapping::story($record);
        if (($story['variants'] ?? []) === []) {
            return ['has no story'];
        }
        $problems = [];
        $nodes = [];
        foreach ($story['variants'] as $name => $variant) {
            try {
                $tree = $this->tree($variant['native']);
            } catch (Throwable $exception) {
                $problems[] = "{$name}: ".$exception->getMessage();

                continue;
            }
            count($tree) === 1 || $problems[] = "{$name}: has ".count($tree).' outer elements instead of one';
            $all = Tree::walk($tree);
            foreach ($all as $node) {
                $problems = [...$problems, ...array_map(fn (string $problem) => "{$name}: {$problem}", Elements::problems($node))];
            }
            $nodes = [...$nodes, ...$all];
        }

        return array_values(array_unique([...$problems, ...self::missing($row, $nodes)]));
    }

    public function tree(object $record): array
    {
        return $this->renderer->tree($record::PARTIAL, $record->toArray());
    }

    /**
     * The names of the form fields and the wire actions of a Blade view, with the changing parts as a wildcard.
     *
     * @return list<string>
     */
    public static function controls(string $blade): array
    {
        $blade = preg_replace('/\{\{--.*?--\}\}/s', '', $blade);
        preg_match_all('/<(?:input(?![^>]*type="hidden")|textarea|select|button)\b[^>]*?\sname="((?:\{\{.*?\}\}|[^"])*)"/s', $blade, $fields);
        preg_match_all('/\swire:(?:click|submit)(?:\.[a-z.]+)?="\$?([A-Za-z_]+)/', $blade, $actions);

        return array_values(array_unique(array_map(fn (string $name) => preg_replace('/\{\{.*?\}\}/s', '*', $name), [...$fields[1], ...$actions[1]])));
    }

    private static function missing(array $row, array $nodes): array
    {
        $blade = Mapping::source($row['component']);
        if ($blade === null) {
            return [];
        }
        $calls = [];
        foreach ($nodes as $node) {
            foreach (['@press', '@change', '@submit', '@refresh', '@dismiss'] as $event) {
                $calls[] = (string) ($node['attributes'][$event] ?? '');
            }
        }
        $missing = array_filter(array_diff(self::controls($blade), array_keys($row['left_out'])), fn (string $control) => array_filter(
            $calls,
            fn (string $call) => str_starts_with($call, $control.'(') || fnmatch("set('".addcslashes($control, '[]')."'*", $call),
        ) === []);

        return array_map(fn (string $control) => "no story sets or calls {$control}, which the web component does", array_values($missing));
    }
}
