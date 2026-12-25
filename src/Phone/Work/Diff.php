<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Code;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\ViewData;

final readonly class Diff
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.diff';

    public Stack $files;

    public function __construct(
        string $text,
        public ?string $ref = null,
    ) {
        $parts = array_filter(preg_split('/^(?=diff --git )/m', $text), fn (string $part) => str_starts_with($part, 'diff --git '));
        $this->files = new Stack(array_map(self::file(...), $parts));
    }

    private static function file(string $part): Fold
    {
        [$head, $rest] = [...explode("\n", rtrim($part), 2), ''];
        $body = explode("\n", preg_match('/^@@.*/ms', $rest, $hunks) === 1 ? $hunks[0] : $rest);
        $name = preg_match('~ b/(.+)$~', $head, $found) === 1 ? $found[1] : $head;
        $added = count(array_filter($body, fn (string $line) => str_starts_with($line, '+')));
        $removed = count(array_filter($body, fn (string $line) => str_starts_with($line, '-')));

        return new Fold($name, new Code(implode("\n", $body)), true, "+{$added} −{$removed}");
    }
}
