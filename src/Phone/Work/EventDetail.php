<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\ViewData;

final readonly class EventDetail
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.event-detail';

    public Stack $body;

    public function __construct(
        string $text,
        bool $open = false,
        public ?string $ref = null,
    ) {
        $lines = explode("\n", $text);
        $body = array_map(fn (string $line) => new Line($line, 'SOFT'), array_values(array_filter($lines, fn (string $line) => trim($line) !== '')));
        $this->body = new Stack(mb_strlen($text) > 160 || count($lines) > 1 ? new Fold(mb_substr($lines[0], 0, 120).'…', $body, $open) : $body);
    }
}
