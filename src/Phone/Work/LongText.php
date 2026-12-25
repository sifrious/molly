<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class LongText
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.long-text';

    public string $text;

    public ?Line $toggle;

    public function __construct(
        string $text,
        bool $all = false,
        public ?string $ref = null,
    ) {
        $short = mb_strlen($text) > 700;
        $this->text = $short && ! $all ? rtrim(mb_substr($text, 0, 600)).'…' : $text;
        $this->toggle = $short ? new Line($all ? 'Show less' : 'Show everything', 'LINK', Press::call('set', 'everything', ! $all)) : null;
    }
}
