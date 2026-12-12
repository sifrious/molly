<?php

namespace Sifrious\Molly\Http;

use Symfony\Component\HttpFoundation\BinaryFileResponse;

class UiAssetController
{
    public function show(string $path, UiAssets $assets): BinaryFileResponse
    {
        $file = $assets->resolve($path);
        abort_if($file === null, 404);

        return response()->file($file, [
            'Content-Type' => $assets->type($file),
            'Cache-Control' => 'public, max-age=31536000, immutable',
            'X-Content-Type-Options' => 'nosniff',
        ]);
    }
}
