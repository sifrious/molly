<?php

namespace Sifrious\Molly\Phone;

use Sifrious\Molly\Phone\Base\Line;

final class Body
{
    public static function of(mixed $content): array
    {
        if ($content === null || $content === '' || $content === []) {
            return [];
        }
        if (is_scalar($content)) {
            return [new Line((string) $content)];
        }
        if (is_array($content)) {
            return array_merge(...array_map(self::of(...), array_values($content)));
        }

        return [$content];
    }
}
