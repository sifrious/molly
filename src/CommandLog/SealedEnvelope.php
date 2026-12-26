<?php

namespace Sifrious\Molly\CommandLog;

use RuntimeException;

final class SealedEnvelope
{
    public const string ALGORITHM = 'x25519-hkdf-sha256-aes256gcm';

    public const string PUBLIC_KEY_PREFIX = 'nyuhpk1_';

    public const string PRIVATE_KEY_PREFIX = 'nyuhsk1_';

    private const string KDF_INFO = 'needs-you health v1';

    private const string ASSOCIATED_DATA = 'needs-you-health/v1';

    private const int TAG_BYTES = 16;

    /**
     * @param  array<string, mixed>  $details
     * @return array{v: int, alg: string, kid: string, epk: string, nonce: string, ct: string}
     */
    public static function seal(string $publicKeyText, array $details): array
    {
        self::requireExtensions();
        $recipientPublic = self::decodeKey($publicKeyText, self::PUBLIC_KEY_PREFIX);
        $ephemeral = sodium_crypto_box_keypair();
        $ephemeralPublic = sodium_crypto_box_publickey($ephemeral);
        $shared = sodium_crypto_scalarmult(sodium_crypto_box_secretkey($ephemeral), $recipientPublic);
        $nonce = random_bytes(12);
        $tag = '';
        $ciphertext = openssl_encrypt(
            json_encode($details, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE),
            'aes-256-gcm',
            self::key($shared, $ephemeralPublic, $recipientPublic),
            OPENSSL_RAW_DATA,
            $nonce,
            $tag,
            self::ASSOCIATED_DATA,
        );
        if ($ciphertext === false) {
            throw new RuntimeException('SEAL_FAILED: Molly could not encrypt the details.');
        }

        return [
            'v' => 1,
            'alg' => self::ALGORITHM,
            'kid' => self::keyId($recipientPublic),
            'epk' => self::encode($ephemeralPublic),
            'nonce' => self::encode($nonce),
            'ct' => self::encode($ciphertext.$tag),
        ];
    }

    /**
     * @param  array<string, mixed>  $envelope
     * @return array<string, mixed>
     */
    public static function open(array $envelope, string $privateKeyText): array
    {
        self::requireExtensions();
        $secret = self::decodeKey($privateKeyText, self::PRIVATE_KEY_PREFIX);
        $ephemeralPublic = self::decode((string) ($envelope['epk'] ?? ''));
        $raw = self::decode((string) ($envelope['ct'] ?? ''));
        $plaintext = openssl_decrypt(
            substr($raw, 0, -self::TAG_BYTES),
            'aes-256-gcm',
            self::key(sodium_crypto_scalarmult($secret, $ephemeralPublic), $ephemeralPublic, sodium_crypto_scalarmult_base($secret)),
            OPENSSL_RAW_DATA,
            self::decode((string) ($envelope['nonce'] ?? '')),
            substr($raw, -self::TAG_BYTES),
            self::ASSOCIATED_DATA,
        );
        if ($plaintext === false) {
            throw new RuntimeException('UNSEAL_FAILED: the private key does not open these details.');
        }

        return json_decode($plaintext, true, flags: JSON_THROW_ON_ERROR);
    }

    public static function publicKeyId(string $publicKeyText): string
    {
        return self::keyId(self::decodeKey($publicKeyText, self::PUBLIC_KEY_PREFIX));
    }

    private static function key(string $shared, string $ephemeralPublic, string $recipientPublic): string
    {
        return hash_hkdf('sha256', $shared, 32, self::KDF_INFO, $ephemeralPublic.$recipientPublic);
    }

    private static function keyId(string $recipientPublic): string
    {
        return substr(self::encode(hash('sha256', $recipientPublic, true)), 0, 12);
    }

    private static function decodeKey(string $text, string $prefix): string
    {
        $text = trim($text);
        if (! str_starts_with($text, $prefix)) {
            throw new RuntimeException("SEAL_KEY_INVALID: the key must start with {$prefix}.");
        }
        $raw = self::decode(substr($text, strlen($prefix)));
        if (strlen($raw) !== 32) {
            throw new RuntimeException('SEAL_KEY_INVALID: the key is not 32 bytes.');
        }

        return $raw;
    }

    private static function encode(string $raw): string
    {
        return rtrim(strtr(base64_encode($raw), '+/', '-_'), '=');
    }

    private static function decode(string $text): string
    {
        return base64_decode(strtr($text, '-_', '+/'), true) ?: '';
    }

    private static function requireExtensions(): void
    {
        if (! function_exists('sodium_crypto_box_keypair') || ! function_exists('openssl_encrypt')) {
            throw new RuntimeException('SEAL_UNAVAILABLE: sealing needs the PHP sodium and openssl extensions.');
        }
    }
}
