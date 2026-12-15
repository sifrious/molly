<?php

/** The sandbox settings of config/molly.php, read while MOLLY_SANDBOX_CONTAINER has the given value. */
function sandboxSettings(string|false $image): array
{
    $previous = [getenv('MOLLY_SANDBOX_CONTAINER'), $_ENV['MOLLY_SANDBOX_CONTAINER'] ?? null, $_SERVER['MOLLY_SANDBOX_CONTAINER'] ?? null];
    $set = function (string|false|null $value, string|false|null $env, string|false|null $server): void {
        putenv($value === false ? 'MOLLY_SANDBOX_CONTAINER' : 'MOLLY_SANDBOX_CONTAINER='.$value);
        foreach (['_ENV' => $env, '_SERVER' => $server] as $global => $text) {
            if (is_string($text)) {
                $GLOBALS[$global]['MOLLY_SANDBOX_CONTAINER'] = $text;
            } else {
                unset($GLOBALS[$global]['MOLLY_SANDBOX_CONTAINER']);
            }
        }
    };
    $set($image, $image, $image);
    try {
        return (require dirname(__DIR__, 3).'/config/molly.php')['sandbox'];
    } finally {
        $set(...$previous);
    }
}

it('names the image of the container with MOLLY_SANDBOX_CONTAINER', function () {
    expect(sandboxSettings('molly-verifier:local')['container'])->toBe('molly-verifier:local');
});

it('names no image when MOLLY_SANDBOX_CONTAINER is not set', function () {
    expect(sandboxSettings(false))->toHaveKey('container')
        ->and(sandboxSettings(false)['container'])->toBeNull();
});

it('keeps allow_unsafe beside the image', function () {
    expect(array_keys(sandboxSettings('molly-verifier:local')))->toBe(['allow_unsafe', 'container']);
});
