<?php

namespace Sifrious\Molly\Http;

use RuntimeException;

class UiAssets
{
    private const TYPES = [
        'js' => 'text/javascript; charset=utf-8',
        'css' => 'text/css; charset=utf-8',
        'woff2' => 'font/woff2',
        'woff' => 'font/woff',
        'txt' => 'text/plain; charset=utf-8',
    ];

    public function directory(): string
    {
        return dirname(__DIR__, 2).'/resources/dist';
    }

    private const PRELOAD_FONTS = [
        'playfair-display-latin-900-normal.woff2',
        'playfair-display-latin-900-italic.woff2',
        'ibm-plex-mono-latin-400-normal.woff2',
    ];

    /** @return array{scripts: list<string>, styles: list<string>, fonts: list<string>} */
    public function entry(string $name = 'resources/js/app.jsx'): array
    {
        $manifest = $this->manifest();
        if (! isset($manifest[$name]['file'])) {
            throw new RuntimeException('UI_ASSETS_MISSING: '.$name.' is not in the built manifest. Run npm run build in the Molly package.');
        }

        return [
            'scripts' => [$manifest[$name]['file']],
            'styles' => array_values($manifest[$name]['css'] ?? []),
            'fonts' => $this->preloadFonts($manifest),
        ];
    }

    public function version(): ?string
    {
        $path = $this->manifestPath();

        return is_file($path) ? md5_file($path) : null;
    }

    public function resolve(string $path): ?string
    {
        if (preg_match('#^[A-Za-z0-9_-]+(?:[./][A-Za-z0-9_-]+)*\.[a-z0-9]+$#', $path) !== 1) {
            return null;
        }

        $directory = realpath($this->directory());
        $file = realpath($this->directory().'/'.$path);
        if ($directory === false || $file === false || ! is_file($file) || ! str_starts_with($file, $directory.DIRECTORY_SEPARATOR)) {
            return null;
        }

        return isset(self::TYPES[$this->extension($file)]) ? $file : null;
    }

    public function type(string $file): string
    {
        return self::TYPES[$this->extension($file)];
    }

    /** @return list<string> */
    private function preloadFonts(array $manifest): array
    {
        $fonts = [];
        foreach ($manifest as $source => $chunk) {
            if (in_array(basename($source), self::PRELOAD_FONTS, true) && isset($chunk['file'])) {
                $fonts[] = $chunk['file'];
            }
        }

        return $fonts;
    }

    private function extension(string $file): string
    {
        return strtolower(pathinfo($file, PATHINFO_EXTENSION));
    }

    private function manifestPath(): string
    {
        return $this->directory().'/.vite/manifest.json';
    }

    /** @return array<string, array<string, mixed>> */
    private function manifest(): array
    {
        $path = $this->manifestPath();
        if (! is_file($path)) {
            throw new RuntimeException('UI_ASSETS_MISSING: '.$path.' does not exist. Run npm run build in the Molly package.');
        }

        return json_decode((string) file_get_contents($path), true, flags: JSON_THROW_ON_ERROR);
    }
}
