<?php

namespace Sifrious\Molly\Phone;

final class Styles
{
    public const string PAGE = 'w-full gap-4 p-4 bg-theme-background';

    public const string PLATE = 'w-full bg-theme-surface border border-theme-outline';

    public const string PLATE_HEAD = 'w-full px-3 py-2 gap-2 items-center justify-between flex-wrap bg-theme-surface-variant border-b border-theme-outline';

    public const string PLATE_BODY = 'w-full gap-3 p-3';

    public const string SUNKEN = 'w-full gap-2 p-3 bg-theme-surface-variant border border-theme-outline-variant';

    public const string STACK = 'w-full gap-3';

    public const string TIGHT = 'w-full gap-1';

    public const string WRAP = 'w-full flex-wrap items-center gap-2';

    public const string TOUCH = 'min-h-[44] justify-center';

    public const string TITLE = 'text-[28] leading-tight font-serif font-bold text-theme-on-surface';

    public const string HEADING = 'text-lg leading-tight font-serif font-bold text-theme-on-surface';

    public const string SUBHEADING = 'text-sm font-semibold text-theme-on-surface';

    public const string BODY = 'text-sm leading-normal text-theme-on-surface';

    public const string STRONG = 'text-sm leading-normal font-semibold text-theme-on-surface';

    public const string SOFT = 'text-sm leading-normal text-theme-on-surface-soft';

    public const string MUTED = 'text-sm leading-normal text-theme-on-surface-variant';

    public const string SMALL = 'text-xs text-theme-on-surface-variant';

    public const string LABEL = 'text-xs font-semibold uppercase text-theme-on-surface-variant';

    public const string MONO = 'text-xs font-mono text-theme-on-surface';

    public const string LINK = 'text-sm leading-normal underline text-theme-accent-2';

    public const array RECIPES = [
        'TITLE' => self::TITLE, 'HEADING' => self::HEADING, 'SUBHEADING' => self::SUBHEADING, 'BODY' => self::BODY, 'STRONG' => self::STRONG, 'SOFT' => self::SOFT,
        'MUTED' => self::MUTED, 'SMALL' => self::SMALL, 'LABEL' => self::LABEL, 'MONO' => self::MONO, 'LINK' => self::LINK,
    ];
}
