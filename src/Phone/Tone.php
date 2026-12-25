<?php

namespace Sifrious\Molly\Phone;

final class Tone
{
    private const array CLASSES = [
        'ready' => 'aqua', 'in_progress' => 'blue', 'waiting' => 'peri', 'blocked' => 'pop', 'unchecked' => 'plain', 'done' => 'quiet',
        'running' => 'open', 'passed' => 'aqua', 'failed' => 'pop', 'review' => 'gold', 'stopped' => 'quiet', 'not_run' => 'quiet', 'unknown' => 'open', 'pending' => 'open', 'completed' => 'aqua',
        'local' => 'aqua', 'cloud' => 'peri', 'approve' => 'aqua', 'fix' => 'pop', 'answer' => 'peri', 'working' => 'blue',
    ];

    private const array BOX = [
        'aqua' => 'bg-theme-aqua border-theme-aqua-edge', 'blue' => 'bg-theme-blue border-theme-blue-edge', 'peri' => 'bg-theme-peri border-theme-peri-edge', 'gold' => 'bg-theme-gold border-theme-gold-edge',
        'pop' => 'bg-theme-pop-tint border-theme-pop', 'plain' => 'bg-theme-surface border-theme-outline-variant', 'quiet' => 'bg-theme-surface-variant border-theme-outline-variant', 'open' => 'bg-theme-surface border-theme-outline',
    ];

    private const array TEXT = ['pop' => 'text-theme-pop-ink', 'plain' => 'text-theme-on-surface-variant', 'quiet' => 'text-theme-on-surface-variant', 'open' => 'text-theme-on-surface'];

    /** @return list<string> */
    public static function names(): array
    {
        return array_keys(self::CLASSES);
    }

    public static function box(string $tone): string
    {
        return self::BOX[self::CLASSES[$tone] ?? 'open'];
    }

    public static function text(string $tone): string
    {
        return self::TEXT[self::CLASSES[$tone] ?? 'open'] ?? 'text-theme-on-tint';
    }
}
