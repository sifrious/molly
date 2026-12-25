<?php

namespace Sifrious\Molly\Redaction;

use Dotenv\Dotenv;
use Dotenv\Exception\InvalidFileException;
use Dotenv\Loader\Loader;
use Dotenv\Loader\Resolver;
use Dotenv\Parser\Entry;
use Dotenv\Parser\Value;
use Dotenv\Repository\Adapter\ArrayAdapter;
use Dotenv\Repository\RepositoryBuilder;
use Dotenv\Repository\RepositoryInterface;
use Generator;
use Throwable;

/**
 * Replace secrets in text Molly records or prints with `[redacted:NAME]`.
 *
 * Three passes run in order: the values of secret-named environment variables
 * from the process and the workspace `.env` (read only), then common token
 * shapes, then, for settings snapshots, every value under a secret-named key.
 */
final class SecretRedactor
{
    /** Environment names whose values are treated as secrets. */
    private const SECRET_NAME = '/(^|_)(KEY|SECRET|TOKEN|PASSWORD|PASSWD|PASSPHRASE|CREDENTIALS?)(_|$)|^AWS_/i';

    /** Settings keys whose values are never stored. */
    private const SECRET_KEY = '/(^|[_\-.])(api_?key|app_key|private_key|access_key|secret_key|secret|token|password|passwd|passphrase|credentials?)$|^aws_/i';

    /** Every name SECRET_NAME matches holds one of these words. */
    private const SECRET_NAME_WORDS = '/key|secret|token|pass|credential|aws_/i';

    /** Values shorter than this, or plain words, are too common to replace safely. */
    private const MIN_LENGTH = 8;

    /** Cap multi-line quote lookahead on the fallback .env parser. */
    private const FALLBACK_QUOTE_MAX_LINES = 64;

    private const FALLBACK_QUOTE_MAX_BYTES = 65536;

    /**
     * phpdotenv 5.8.1 lexes every backslash and dollar sign as its own token, at about
     * half a microsecond each. Past this many in a file, parseDotenvLinearly() reads it
     * instead: the same entries and values as Dotenv::parse(), in linear time.
     */
    private const STRICT_PARSE_MAX_TOKENS = 65536;

    /**
     * In a file phpdotenv rejects, a value that refers to other names is resolved with
     * every combination of the values those names were given on earlier lines, and with
     * each undefined. Past this many resolves in a file, or this many bytes of earlier
     * values, the redactor fails closed instead of guessing (UnreadableEnvironment).
     */
    private const TOLERANT_RESOLVES_MAX = 65536;

    private const TOLERANT_HISTORY_MAX_BYTES = 33_554_432;

    /**
     * A `$` followed, after an optional `{` and name characters, by another `$`. Only
     * there can phpdotenv's resolver run a variable on into the text resolved after it,
     * and so read a name no whole ${NAME} in the file spells.
     */
    private const DOTENV_RUN_ON = '/\$(\{[A-Za-z0-9_.]*)?\$/';

    /** What every string becomes when the workspace .env cannot be read safely. */
    private const UNREADABLE = '[redacted:workspace-env]';

    /** phpdotenv's lexer: the bytes that end a run of ordinary characters. */
    private const DOTENV_NOT_ORDINARY = " \t\n\r\x0B\x0C\\'\"#\$";

    private const DOTENV_INITIAL = 0;

    private const DOTENV_UNQUOTED = 1;

    private const DOTENV_SINGLE = 2;

    private const DOTENV_DOUBLE = 3;

    private const DOTENV_ESCAPE = 4;

    private const DOTENV_WHITESPACE = 5;

    private const DOTENV_COMMENT = 6;

    /** phpdotenv's escapes in double quotes besides \", \\ and \$. */
    private const DOTENV_ESCAPES = ['f' => "\f", 'n' => "\n", 'r' => "\r", 't' => "\t", 'v' => "\v"];

    private const DOTENV_DOUBLE_QUOTED_ESCAPES = [
        '\\\\' => '\\', '\\"' => '"', '\\$' => '$',
        '\\f' => "\f", '\\n' => "\n", '\\r' => "\r", '\\t' => "\t", '\\v' => "\v",
    ];

    /** @var array<string, string> token kind => pattern */
    private const SHAPES = [
        'private_key' => '/-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----/s',
        'github_token' => '/\bgh[pousr]_[A-Za-z0-9]{36,255}\b/',
        'github_pat' => '/\bgithub_pat_[A-Za-z0-9_]{22,255}\b/',
        'api_key' => '/\bsk-(?:[A-Za-z0-9_-]+-)?[A-Za-z0-9_-]{20,}/',
        'app_key' => '/\bbase64:[A-Za-z0-9+\/]{32,}={0,2}/',
        'jwt' => '/\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}/',
        'aws_access_key' => '/\b(?:AKIA|ASIA)[0-9A-Z]{16}\b/',
    ];

    public function text(string $text, ?string $workspace = null): string
    {
        return $this->replace($text, $this->environmentSecrets($workspace));
    }

    /** Redact every string inside a value, keys included. */
    public function value(mixed $value, ?string $workspace = null): mixed
    {
        return $this->walk($value, $this->environmentSecrets($workspace), false);
    }

    /**
     * Redact a settings or effective-config snapshot. A value under a secret-named
     * key is replaced whole, whatever it holds.
     */
    public function settings(mixed $value, ?string $workspace = null): mixed
    {
        return $this->walk($value, $this->environmentSecrets($workspace), true);
    }

    public static function isSecretName(string $name): bool
    {
        return preg_match(self::SECRET_NAME, $name) === 1;
    }

    /** @param  array<string, string>|null  $secrets  null when the workspace .env is unreadable */
    private function walk(mixed $value, ?array $secrets, bool $byKey): mixed
    {
        if (is_string($value)) {
            return $this->replace($value, $secrets);
        }
        if (! is_array($value)) {
            return $value;
        }

        $redacted = [];
        $position = 0;
        foreach ($value as $key => $item) {
            $name = is_string($key) ? $this->replace($key, $secrets) : $key;
            // Unreadable: every key reads the same, so number them to keep each item.
            if ($secrets === null && is_string($key)) {
                $name = self::UNREADABLE.':'.$position;
            }
            $position++;
            $redacted[$name] = $byKey && is_string($key) && preg_match(self::SECRET_KEY, $key) === 1 && $item !== null
                ? '[redacted:'.$key.']'
                : $this->walk($item, $secrets, $byKey);
        }

        return $redacted;
    }

    /** @param  array<string, string>|null  $secrets  null when the workspace .env is unreadable */
    private function replace(string $text, ?array $secrets): string
    {
        if ($text === '') {
            return $text;
        }
        if ($secrets === null) {
            return self::UNREADABLE;
        }
        if ($secrets !== []) {
            $text = strtr($text, $secrets);
        }
        foreach (self::SHAPES as $kind => $pattern) {
            if (preg_match($pattern, $text) === 1) {
                $text = (string) preg_replace($pattern, '[redacted:'.$kind.']', $text);
            }
        }

        return $text;
    }

    /**
     * Secret values from the process environment and the workspace `.env`, mapped
     * to their replacement. strtr() tries longer values first.
     *
     * @return array<string, string>|null null when the workspace .env cannot be read
     *                                    in a way proved to find every secret in it
     */
    private function environmentSecrets(?string $workspace): ?array
    {
        // The first name seen for a value labels it. Filling $secrets directly, rather than
        // collecting every pair first, keeps a very large workspace .env within memory.
        $secrets = [];
        foreach ([getenv(), $_ENV, $_SERVER] as $source) {
            foreach (is_array($source) ? $source : [] as $name => $value) {
                if (is_string($name) && is_string($value) && self::isSecretName($name) && $this->worthRedacting($value)) {
                    $secrets[$value] ??= '[redacted:'.$name.']';
                }
            }
        }
        try {
            foreach ($this->workspaceEnvironment($workspace) as [$name, $value]) {
                if (is_string($name) && is_string($value) && self::isSecretName($name) && $this->worthRedacting($value)) {
                    $secrets[$value] ??= '[redacted:'.$name.']';
                }
            }
        } catch (UnreadableEnvironment) {
            return null;
        }

        return $secrets;
    }

    private function worthRedacting(string $value): bool
    {
        $value = trim($value);
        if (strlen($value) < self::MIN_LENGTH) {
            return false;
        }

        return ! (ctype_alpha($value) && strlen($value) < 16);
    }

    /**
     * @return iterable<array{0: string, 1: string}>
     */
    private function workspaceEnvironment(?string $workspace): iterable
    {
        if ($workspace === null || $workspace === '') {
            return [];
        }
        $path = rtrim($workspace, '/').'/.env';
        if (! is_file($path) || is_link($path) || ! is_readable($path)) {
            return [];
        }

        $contents = (string) file_get_contents($path);

        try {
            $variables = $this->costlyForPhpdotenv($contents)
                ? $this->parseDotenvLinearly($contents, true)
                : Dotenv::parse($contents);
        } catch (Throwable) {
            return $this->parseEnvironmentTolerantly($contents);
        }

        $pairs = [];
        foreach ($variables as $name => $value) {
            if (is_string($name) && is_string($value)) {
                $pairs[] = [$name, $value];
            }
        }

        // A bad quote can swallow the secret lines after it into a value phpdotenv still
        // accepts. Each of those lines is also read on its own, as for a rejected file.
        if ($this->joinsASecretLine($contents)) {
            return (function () use ($pairs, $contents): Generator {
                yield from $pairs;
                yield from $this->parseEnvironmentTolerantly($contents);
            })();
        }

        return $pairs;
    }

    /**
     * Whether Lines::process() joins a line that assigns a secret name into the
     * multi-line value of an earlier line.
     */
    private function joinsASecretLine(string $contents): bool
    {
        if (! str_contains($contents, '="')) {
            return false;
        }
        $multiline = false;
        foreach ($this->lineStarts($contents) as $start) {
            $line = $this->lineAt($contents, $start);
            if ($multiline) {
                $name = $this->dotenvLineName($line);
                if ($name !== null && self::isSecretName($name)) {
                    return true;
                }
                $multiline = ! $this->looksLikeDotenvMultilineStop($line, false);
            } else {
                $multiline = $this->looksLikeDotenvMultilineStart($line);
            }
        }

        return false;
    }

    /**
     * The name a line would assign read on its own, the way EntryParser reads it: the
     * text before the first "=", trimmed, without "export" and its space, and without
     * quotes around it. Names phpdotenv would reject are returned too, since the check
     * only adds candidates.
     */
    private function dotenvLineName(string $line): ?string
    {
        $equals = strpos($line, '=');
        if ($equals === false) {
            return null;
        }
        $name = trim(substr($line, 0, $equals));
        if (preg_match('/^export\s+(.*)$/s', $name, $export) === 1) {
            $name = trim($export[1]);
        }
        if (strlen($name) > 2 && ($name[0] === '"' || $name[0] === "'") && $name[-1] === $name[0]) {
            $name = substr($name, 1, -1);
        }

        return $name;
    }

    private function costlyForPhpdotenv(string $contents): bool
    {
        return substr_count($contents, '\\') + substr_count($contents, '$') > self::STRICT_PARSE_MAX_TOKENS;
    }

    /**
     * Dotenv::parse() from phpdotenv 5.8.1, with EntryParser::parse() replaced by
     * parseDotenvEntry(), which returns the same names and values in linear time.
     * Lines, Entry, Loader and the repository are phpdotenv's own, so line joining,
     * later-wins and ${NAME} resolution are unchanged. Every entry is still read, so a
     * file phpdotenv rejects is rejected; with $secretsOnly, only the values under secret
     * names, and under names some ${NAME} refers to, are kept, so a file of many other
     * names is not held in memory as entries.
     *
     * @return array<array-key, string|null>
     *
     * @throws InvalidFileException
     */
    private function parseDotenvLinearly(string $contents, bool $secretsOnly = false): array
    {
        // StringStore::read() drops a leading byte order mark.
        if (str_starts_with($contents, "\xEF\xBB\xBF")) {
            $contents = substr($contents, 3);
        }
        $starts = $this->lineStarts($contents);

        // Without "${" in the file no value refers to another, and the loader would set
        // each name to its characters in order (or clear it, for a name with no `=`).
        $interpolates = str_contains($contents, '${');
        $referenced = $interpolates ? $this->referencedDotenvNames($contents, $starts) : [];
        $entries = [];
        $variables = [];
        foreach ($this->dotenvEntryLines($contents, $starts) as $raw) {
            $entry = $this->parseDotenvEntry($raw);
            if ($entry === null) {
                throw new InvalidFileException('Failed to parse dotenv file.');
            }
            if ($secretsOnly && $referenced !== null && ! isset($referenced[$entry[0]]) && ! self::isSecretName($entry[0])) {
                continue;
            }
            if ($interpolates) {
                $entries[] = new Entry($entry[0], $entry[1]);
            } else {
                $variables[$entry[0]] = $entry[1]?->getChars();
            }
        }

        return $interpolates ? (new Loader)->load($this->dotenvRepository(), $entries) : $variables;
    }

    /**
     * Lines::process() from phpdotenv 5.8.1: comments and blank lines dropped, and a
     * double-quoted value that runs across lines joined into one entry. Each line is
     * read from $contents when it is reached, so a large file is not held line by line.
     *
     * @param  list<int>  $lineStarts  the offset each line starts at, from lineStarts()
     * @return Generator<int, string>
     */
    private function dotenvEntryLines(string $contents, array $lineStarts): Generator
    {
        $multiline = false;
        $buffer = [];
        foreach ($lineStarts as $start) {
            $line = $this->lineAt($contents, $start);
            $starts = ! $multiline && $this->looksLikeDotenvMultilineStart($line);
            if ($starts) {
                $multiline = true;
            }
            if ($multiline) {
                $buffer[] = $line;
                if ($this->looksLikeDotenvMultilineStop($line, $starts)) {
                    $multiline = false;
                    $line = implode("\n", $buffer);
                    $buffer = [];
                }
            }
            if (! $multiline && ! $this->dotenvCommentOrWhitespace($line)) {
                yield $line;
            }
        }
        if ($multiline) {
            yield implode("\n", $buffer);
        }
    }

    /**
     * The names some ${NAME} in the lines refers to. Resolving a value reads no others,
     * unless a variable can run on into the text after it (DOTENV_RUN_ON): then any
     * name may be read, and null says so.
     *
     * @param  list<int>  $lineStarts  the offset each line starts at, from lineStarts()
     * @return array<string, true>|null
     */
    private function referencedDotenvNames(string $contents, array $lineStarts): ?array
    {
        $referenced = [];
        foreach ($lineStarts as $start) {
            $line = $this->lineAt($contents, $start);
            if (! str_contains($line, '$')) {
                continue;
            }
            if (preg_match(self::DOTENV_RUN_ON, $line) === 1) {
                return null;
            }
            if (str_contains($line, '${') && preg_match_all('/\$\{([a-zA-Z0-9_.]+)\}/', $line, $references) > 0) {
                $referenced += array_fill_keys($references[1], true);
            }
        }

        return $referenced;
    }

    /** The repository Dotenv::parse() loads into: an in-memory array, nothing else. */
    private function dotenvRepository(): RepositoryInterface
    {
        return RepositoryBuilder::createWithNoAdapters()->addAdapter(ArrayAdapter::class)->make();
    }

    /**
     * EntryParser::parse() from phpdotenv 5.8.1: the name and value of one raw entry,
     * or null where phpdotenv reports an error. The value is null for a name with no `=`.
     * With $keep, an entry under a name that is neither secret nor a key of $keep is
     * also null, and its value is not read.
     *
     * @param  array<string, true>|null  $keep
     * @return array{0: string, 1: Value|null}|null
     */
    private function parseDotenvEntry(string $entry, ?array $keep = null): ?array
    {
        $parts = explode('=', $entry, 2);
        if (isset($parts[1])) {
            $name = trim($parts[0], " \n\r\t\0\x0B");
            $value = trim($parts[1], " \n\r\t\0\x0B");
        } else {
            $name = $entry;
            $value = null;
        }
        if ($name === '') {
            return null;
        }
        $name = $this->parseDotenvName($name);
        if ($name === null || ($keep !== null && ! isset($keep[$name]) && ! self::isSecretName($name))) {
            return null;
        }

        if ($value === null) {
            return [$name, null];
        }
        $parsed = $this->parseDotenvValue($value);

        return $parsed === null ? null : [$name, $parsed];
    }

    /** EntryParser::parseName() from phpdotenv 5.8.1, or null where it reports an error. */
    private function parseDotenvName(string $name): ?string
    {
        if (strlen($name) > 6 && substr($name, 0, 6) === 'export' && ctype_space($name[6])) {
            $name = ltrim(substr($name, 6), " \t\n\r\v\f");
        }
        if (strlen($name) >= 3 && (($name[0] === '"' && $name[-1] === '"') || ($name[0] === "'" && $name[-1] === "'"))) {
            $name = substr($name, 1, -1);
        }
        if (preg_match('~\A[a-zA-Z0-9_.]+\z~', $name) !== 1
            && @preg_match('~\A[\p{Ll}\p{Lu}\p{M}\p{N}_.]+\z~u', $name) !== 1) {
            return null;
        }

        return $name;
    }

    /**
     * EntryParser::parseValue() from phpdotenv 5.8.1, without its lexer. The states and
     * transitions are phpdotenv's. A stretch of characters the current state copies
     * as they are is taken in one step, and so is a run of backslashes in double quotes
     * (each pair is one backslash, and an odd one escapes the next character). So the
     * work is linear in the value with a small constant, where phpdotenv pays about half
     * a microsecond for every backslash. Returns null where phpdotenv reports an error.
     */
    private function parseDotenvValue(string $value): ?Value
    {
        if (trim($value, " \n\r\t\0\x0B") === '') {
            return Value::blank();
        }
        if (preg_match('~\A(?|([^\s\\\\\'"#$]{1,1000})|\'([^\']*)\'|"([^"\\\\$]*)")\z~', $value, $matches) === 1) {
            return Value::blank()->append($matches[1], false);
        }
        // A whole double-quoted value whose every backslash starts a valid escape and that
        // refers to no variable: the lexer would only unescape it, so do that in one call.
        // Only for ASCII, since an escape reads the bytes after it as UTF-8 (see below).
        if (preg_match('~\A"((?:[^"\\\\$]++|\\\\["\\\\$fnrtv])*+)"\z~', $value, $matches) === 1
            && preg_match('~[\x80-\xFF]~', $matches[1]) !== 1) {
            return Value::create(strtr($matches[1], self::DOTENV_DOUBLE_QUOTED_ESCAPES), []);
        }

        $length = strlen($value);
        $chars = '';
        $pending = '';
        $counted = 0;
        $vars = [];
        $state = self::DOTENV_INITIAL;
        $i = 0;

        while ($i < $length) {
            $byte = $value[$i];
            switch ($state) {
                case self::DOTENV_INITIAL:
                    if ($byte === "'") {
                        $state = self::DOTENV_SINGLE;
                        $i++;
                    } elseif ($byte === '"') {
                        $state = self::DOTENV_DOUBLE;
                        $i++;
                    } elseif ($byte === '#') {
                        $state = self::DOTENV_COMMENT;
                        $i = $length;
                    } elseif ($byte === '$') {
                        $chars .= $pending;
                        $counted += mb_strlen($pending, 'UTF-8');
                        $vars[] = $counted;
                        $pending = '$';
                        $state = self::DOTENV_UNQUOTED;
                        $i++;
                    } else {
                        // The first token is kept as written: one backslash, a run of up to
                        // 1000 line breaks or other whitespace, or ordinary characters.
                        if ($byte === "\r" || $byte === "\n") {
                            $token = min(1000, strspn($value, "\r\n", $i));
                        } elseif ($byte === ' ' || $byte === "\t" || $byte === "\x0B" || $byte === "\x0C") {
                            $token = min(1000, strspn($value, " \t\x0B\x0C", $i));
                        } else {
                            $token = 1;
                        }
                        $pending .= substr($value, $i, $token);
                        $i += $token;
                        $state = self::DOTENV_UNQUOTED;
                    }
                    break;
                case self::DOTENV_UNQUOTED:
                    $run = strcspn($value, "#\$ \t\n\r\x0B\x0C", $i);
                    if ($run > 0) {
                        $pending .= substr($value, $i, $run);
                        $i += $run;
                    } elseif ($byte === '#') {
                        $state = self::DOTENV_COMMENT;
                        $i = $length;
                    } elseif ($byte === '$') {
                        $chars .= $pending;
                        $counted += mb_strlen($pending, 'UTF-8');
                        $vars[] = $counted;
                        $pending = '$';
                        $i++;
                    } else {
                        $state = self::DOTENV_WHITESPACE;
                        $i++;
                    }
                    break;
                case self::DOTENV_SINGLE:
                    $run = strcspn($value, "'", $i);
                    $pending .= substr($value, $i, $run);
                    $i += $run;
                    if ($i < $length) {
                        $state = self::DOTENV_WHITESPACE;
                        $i++;
                    }
                    break;
                case self::DOTENV_DOUBLE:
                    $run = strcspn($value, '"\\$', $i);
                    if ($run > 0) {
                        $pending .= substr($value, $i, $run);
                        $i += $run;
                    } elseif ($byte === '"') {
                        $state = self::DOTENV_WHITESPACE;
                        $i++;
                    } elseif ($byte === '$') {
                        $chars .= $pending;
                        $counted += mb_strlen($pending, 'UTF-8');
                        $vars[] = $counted;
                        $pending = '$';
                        $i++;
                    } else {
                        $run = strspn($value, '\\', $i);
                        $pending .= str_repeat('\\', intdiv($run, 2));
                        $i += $run;
                        if ($run % 2 === 1) {
                            $state = self::DOTENV_ESCAPE;
                        }
                    }
                    break;
                case self::DOTENV_ESCAPE:
                    if ($byte === '"' || $byte === '\\' || $byte === '$') {
                        $pending .= $byte;
                    } elseif (isset(self::DOTENV_ESCAPES[$byte])) {
                        // The lexer gives the escape its whole token: the letter and the
                        // ordinary bytes after it, up to 1000 in all. processToken() keeps
                        // the rest through Str::substr(), that is mb_substr() in UTF-8,
                        // which writes "?" for each invalid UTF-8 sequence, and for a
                        // character the 1000-byte limit cuts in two.
                        $token = min(1000, strcspn($value, self::DOTENV_NOT_ORDINARY, $i));
                        $pending .= self::DOTENV_ESCAPES[$byte].mb_substr(substr($value, $i, $token), 1, null, 'UTF-8');
                        $state = self::DOTENV_DOUBLE;
                        $i += $token;
                        break;
                    } else {
                        return null;
                    }
                    $state = self::DOTENV_DOUBLE;
                    $i++;
                    break;
                case self::DOTENV_WHITESPACE:
                    $i += strspn($value, " \t\n\r\x0B\x0C", $i);
                    if ($i < $length) {
                        if ($value[$i] !== '#') {
                            return null;
                        }
                        $state = self::DOTENV_COMMENT;
                        $i = $length;
                    }
                    break;
                default:
                    $i = $length;
            }
        }

        if ($state === self::DOTENV_SINGLE || $state === self::DOTENV_DOUBLE || $state === self::DOTENV_ESCAPE) {
            return null;
        }

        $chars .= $pending;

        // Resolver::resolve() only ever replaces ${NAME}, so without "${" in the value it
        // returns the characters unchanged and the variable offsets can be dropped.
        return Value::create($chars, str_contains($chars, '${') ? $vars : []);
    }

    /**
     * Read a file phpdotenv rejects. Two passes are chained, so one bad line never
     * hides another secret:
     *
     * - A lenient pass that registers every well-formed KEY=VALUE line on its own,
     *   and quoted values across up to 64 lines. It keeps each value both unescaped
     *   and as written.
     * - An exact pass that reads each line, and each multi-line double-quoted value,
     *   the way phpdotenv 5.8.1 would read it, so \$, \\, \n and ${NAME} give the same
     *   value phpdotenv gives a valid file holding those lines.
     *
     * Only secret-named pairs are yielded, since nothing else is redacted. A pair may
     * repeat: the redactor keeps the first name it sees for each value, so a repeat
     * changes nothing. Pairs are yielded as they are read, so a large file never
     * holds a second copy of its values in memory.
     *
     * @return Generator<int, array{0: string, 1: string}>
     */
    private function parseEnvironmentTolerantly(string $contents): Generator
    {
        // Lines are held as their offsets in $contents, not as strings, so a file of many
        // lines costs a few bytes per line rather than a copy of each one.
        $starts = $this->lineStarts($contents);

        // A secret name is part of its line, so only lines holding one of the words in
        // SECRET_NAME can assign one. Without "${" no value refers to another name, and
        // only those lines need to be read. A line the match cannot judge stays a candidate.
        $candidates = [];
        foreach ($starts as $i => $start) {
            if (preg_match(self::SECRET_NAME_WORDS, $this->lineAt($contents, $start)) !== 0) {
                $candidates[] = $i;
            }
        }
        $interpolates = str_contains($contents, '${');

        yield from $this->lenientEnvironmentPairs($candidates, $contents, $starts);
        yield from $this->exactEnvironmentPairs($interpolates ? array_keys($starts) : $candidates, $contents, $starts, $interpolates);
    }

    /**
     * The offset each line of $contents starts at. Lines split on CRLF, CR or LF as
     * preg_split() splits them, so a trailing line break leaves an empty last line. A
     * leading byte order mark is not part of the first line.
     *
     * @return list<int>
     */
    private function lineStarts(string $contents): array
    {
        $start = str_starts_with($contents, "\u{FEFF}") ? 3 : 0;
        $starts = [$start];
        $length = strlen($contents);
        while (($end = $start + strcspn($contents, "\r\n", $start)) < $length) {
            $start = $end + ($contents[$end] === "\r" && ($contents[$end + 1] ?? '') === "\n" ? 2 : 1);
            $starts[] = $start;
        }

        return $starts;
    }

    /** The line that starts at $start in $contents, without its line break. */
    private function lineAt(string $contents, int $start): string
    {
        return substr($contents, $start, strcspn($contents, "\r\n", $start));
    }

    /** Lines $first to $last, by index into $lineStarts, joined with "\n" as Lines::process() joins them. */
    private function joinedLines(string $contents, array $lineStarts, int $first, int $last): string
    {
        $lines = [];
        for ($i = $first; $i <= $last; $i++) {
            $lines[] = $this->lineAt($contents, $lineStarts[$i]);
        }

        return implode("\n", $lines);
    }

    /**
     * Secret-named assignments only. A line under any other name is skipped
     * without reading its value, and never consumes the lines after it. Only a
     * quote that does not close on its own line is looked for on later lines.
     *
     * @param  list<int>  $candidates  the indices of the lines that may assign a secret name
     * @param  list<int>  $lineStarts  the offset each line starts at, from lineStarts()
     * @return Generator<int, array{0: string, 1: string}>
     */
    private function lenientEnvironmentPairs(array $candidates, string $contents, array $lineStarts): Generator
    {
        $open = [];
        foreach ($candidates as $i) {
            $line = $this->lineAt($contents, $lineStarts[$i]);
            $assignment = $this->splitEnvironmentAssignment($line);
            if ($assignment === null || ! self::isSecretName($assignment[0])) {
                continue;
            }
            $values = $this->parseSingleLineEnvironmentAssignment($assignment);
            if ($values === []) {
                $open[$i] = $assignment;
            }
            foreach ($values as $value) {
                yield [$assignment[0], $value];
            }
        }

        $next = 0;
        foreach ($open as $i => $assignment) {
            if ($i < $next) {
                continue;
            }
            $parsed = $this->parseMultilineQuotedAssignment($assignment, $contents, $lineStarts, $i);
            if ($parsed === null) {
                continue;
            }
            foreach ($parsed[0] as $value) {
                yield [$assignment[0], $value];
            }
            $next = $i + $parsed[1] + 1;
        }
    }

    /**
     * Every line, and every double-quoted value phpdotenv would join across lines,
     * parsed exactly as phpdotenv parses an entry. A start line's search for its
     * closing line stops at the first line holding a double quote, and every start
     * line holds one, so each line is searched at most once and the pass is linear.
     *
     * @param  list<int>  $indices  the indices of the lines to read: every line when a
     *                              value may refer to another, else the candidates
     * @param  list<int>  $lineStarts  the offset each line starts at, from lineStarts()
     * @return Generator<int, array{0: string, 1: string}>
     */
    private function exactEnvironmentPairs(array $indices, string $contents, array $lineStarts, bool $interpolates): Generator
    {
        $count = count($lineStarts);
        // Without "${" no value refers to another, so nothing needs to be remembered.
        // With it, only the names some ${NAME} refers to are, since resolving a value
        // reads no others, and a value under any other name that is not secret is
        // never read.
        $repository = $interpolates ? $this->dotenvRepository() : null;
        $referenced = $interpolates ? $this->referencedDotenvNames($contents, $lineStarts) : [];
        $history = [];
        $budget = ['resolves' => self::TOLERANT_RESOLVES_MAX, 'bytes' => self::TOLERANT_HISTORY_MAX_BYTES];

        foreach ($indices as $i) {
            $line = $this->lineAt($contents, $lineStarts[$i]);
            if (! $this->dotenvCommentOrWhitespace($line)) {
                $entry = $this->parseDotenvEntry($line, $referenced);
                if ($entry !== null && $entry[1] !== null) {
                    foreach ($this->dotenvValueForms($entry[0], $entry[1], $repository, $history, $referenced, $budget) as $form) {
                        yield [$entry[0], $form];
                    }
                }
            }
            if (! $this->looksLikeDotenvMultilineStart($line)) {
                continue;
            }
            for ($j = $i + 1; $j < $count; $j++) {
                if ($this->looksLikeDotenvMultilineStop($this->lineAt($contents, $lineStarts[$j]), false)) {
                    $joined = $this->joinedLines($contents, $lineStarts, $i, $j);
                    $entry = $this->dotenvCommentOrWhitespace($joined) ? null : $this->parseDotenvEntry($joined, $referenced);
                    if ($entry !== null && $entry[1] !== null) {
                        foreach ($this->dotenvValueForms($entry[0], $entry[1], $repository, $history, $referenced, $budget) as $form) {
                            yield [$entry[0], $form];
                        }
                    }
                    break;
                }
            }
        }
    }

    /**
     * The forms of one value to redact, empty for a name that is not secret. With a
     * repository, ${NAME} is resolved the way phpdotenv's loader does. Lines phpdotenv
     * would not keep may sit in between, so the value is resolved with every
     * combination of the values each name it refers to was given on an earlier line
     * (every form of each), and of each name undefined, as well as with the latest.
     * Each referenced name's values are remembered in $history. When that is not
     * proved to cover what phpdotenv reads (a variable that can run on into the text
     * after it), or the budget runs out, UnreadableEnvironment is thrown.
     *
     * @param  array<string, array<string, true>>  $history  every value each referenced name was given
     * @param  array<string, true>|null  $referenced  the names some ${NAME} refers to; null for any
     * @param  array{resolves: int, bytes: int}  $budget
     * @return list<string>
     *
     * @throws UnreadableEnvironment
     */
    private function dotenvValueForms(string $name, Value $value, ?RepositoryInterface $repository, array &$history, ?array $referenced, array &$budget): array
    {
        $chars = $value->getChars();
        $secret = self::isSecretName($name);
        if ($repository === null) {
            return $secret ? [$chars] : [];
        }
        $tracked = $referenced === null || isset($referenced[$name]);
        if (! $secret && ! $tracked) {
            return [];
        }

        // Every form held at once, in this call and in $history, is charged to the byte budget
        // before it is built, since a few earlier values of each of two names multiply.
        $forms = [$chars => true];
        $held = strlen($chars) + 64;
        $latest = $chars;
        if ($value->getVars() !== []) {
            if (preg_match(self::DOTENV_RUN_ON, $chars) === 1) {
                throw new UnreadableEnvironment('A variable may run on into the text resolved after it.');
            }
            $latest = Resolver::resolve($repository, $value);
            $forms[$latest] = true;
            $held += strlen($latest) + 64;

            preg_match_all('/\$\{([a-zA-Z0-9_.]+)\}/', $chars, $references);
            $choices = [];
            $combinations = 1;
            // The longest a form can be: the text of the value, and for each reference in it
            // the longest earlier value of the name it refers to.
            $longest = [];
            foreach (array_unique($references[1]) as $reference) {
                $choices[$reference] = [...array_keys($history[$reference] ?? []), null];
                $combinations *= count($choices[$reference]);
                if ($combinations > $budget['resolves']) {
                    throw new UnreadableEnvironment('Too many combinations of earlier values to resolve.');
                }
                $longest[$reference] = max(array_map(static fn ($form): int => strlen((string) $form), $choices[$reference]));
            }
            $length = strlen($chars);
            foreach ($references[1] as $reference) {
                $length += $longest[$reference];
            }
            if ($combinations * ($length + 64) > $budget['bytes'] - $held) {
                throw new UnreadableEnvironment('The combinations of earlier values would take too much memory.');
            }
            $budget['resolves'] -= $combinations;

            $saved = [];
            foreach (array_keys($choices) as $reference) {
                $saved[$reference] = $repository->get($reference);
            }
            foreach ($this->combinations($choices) as $combination) {
                foreach ($combination as $reference => $alternative) {
                    $alternative === null ? $repository->clear((string) $reference) : $repository->set((string) $reference, $alternative);
                }
                $form = Resolver::resolve($repository, $value);
                if (! isset($forms[$form])) {
                    $forms[$form] = true;
                    $held += strlen($form) + 64;
                    if ($held > $budget['bytes']) {
                        throw new UnreadableEnvironment('Too many forms of one value to hold.');
                    }
                }
            }
            foreach ($saved as $reference => $current) {
                $current === null ? $repository->clear((string) $reference) : $repository->set((string) $reference, $current);
            }
        }

        // What is kept for the rest of the file: the forms of a name some ${NAME} refers
        // to, and of a secret name, which the caller keeps to redact with.
        $kept = [];
        if ($tracked) {
            $kept[$name] = true;
        }
        if ($secret) {
            $kept["\0secret"] = true;
        }
        foreach (array_keys($kept) as $key) {
            foreach (array_keys($forms) as $form) {
                $form = (string) $form;
                if (! isset($history[$key][$form])) {
                    $history[$key][$form] = true;
                    $budget['bytes'] -= strlen($form) + 64;
                }
            }
        }
        if ($budget['bytes'] < 0) {
            throw new UnreadableEnvironment('Too many earlier values to remember.');
        }
        if ($tracked) {
            $repository->set($name, $latest);
        }

        return $secret ? array_map('strval', array_keys($forms)) : [];
    }

    /**
     * Every way to pick one item from each list, keyed as $choices is.
     *
     * @param  array<string, list<string|null>>  $choices
     * @return Generator<int, array<string, string|null>>
     */
    private function combinations(array $choices): Generator
    {
        if ($choices === []) {
            yield [];

            return;
        }
        $key = array_key_first($choices);
        $options = $choices[$key];
        unset($choices[$key]);
        foreach ($this->combinations($choices) as $rest) {
            foreach ($options as $option) {
                yield [$key => $option] + $rest;
            }
        }
    }

    /** Lines::isCommentOrWhitespace() from phpdotenv 5.8.1. */
    private function dotenvCommentOrWhitespace(string $line): bool
    {
        $line = trim($line, " \n\r\t\0\x0B");

        return $line === '' || $line[0] === '#';
    }

    /** Lines::looksLikeMultilineStart() from phpdotenv 5.8.1. */
    private function looksLikeDotenvMultilineStart(string $line): bool
    {
        $position = strpos($line, '="');
        if ($position === false) {
            return false;
        }
        $hash = strpos($line, '#');
        if ($hash !== false && $hash < $position) {
            return false;
        }

        return ! $this->looksLikeDotenvMultilineStop($line, true);
    }

    /**
     * Lines::looksLikeMultilineStop() from phpdotenv 5.8.1, which counts the quotes not
     * preceded by a backslash once escaped backslashes are removed. That count is every
     * quote less every backslash-quote pair, so no regular expression is needed.
     */
    private function looksLikeDotenvMultilineStop(string $line, bool $started): bool
    {
        if (! str_contains($line, '"')) {
            return false;
        }
        $line = str_replace('\\\\', '', $line);
        $count = substr_count($line, '"') - substr_count($line, '\\"');

        return $started ? $count > 1 : $count >= 1;
    }

    /**
     * Every form of the value of one lenient KEY=VALUE line: a quoted value both
     * unescaped and as written. Empty when the quote does not close on the line.
     *
     * @param  array{0: string, 1: string}  $assignment
     * @return list<string>
     */
    private function parseSingleLineEnvironmentAssignment(array $assignment): array
    {
        $raw = $assignment[1];
        if ($raw !== '' && ($raw[0] === '"' || $raw[0] === "'")) {
            $closed = $this->closingQuoteOffset(substr($raw, 1), $raw[0]);
            if ($closed === null) {
                return [];
            }
            $inner = substr($raw, 1, $closed);

            return [$this->unescapeEnvironmentValue($raw[0], $inner), $inner];
        }

        if (str_starts_with(ltrim($raw), '#')) {
            return [''];
        }

        $unquoted = preg_replace('/\s+#.*$/', '', $raw);
        if (! is_string($unquoted)) {
            $unquoted = $raw;
        }
        $unquoted = trim($unquoted);

        // A stray closing quote, as after a bad quote on the line before: with and without it.
        if ($unquoted !== '' && ($unquoted[-1] === '"' || $unquoted[-1] === "'")) {
            return [$unquoted, substr($unquoted, 0, -1)];
        }

        return [$unquoted];
    }

    /**
     * A quoted value that closes on a later line: its forms and the lines it took.
     *
     * @param  array{0: string, 1: string}  $assignment
     * @param  list<int>  $lineStarts  the offset each line starts at, from lineStarts()
     * @return array{0: list<string>, 1: int}|null
     */
    private function parseMultilineQuotedAssignment(array $assignment, string $contents, array $lineStarts, int $index): ?array
    {
        $raw = $assignment[1];
        if ($raw === '' || ($raw[0] !== '"' && $raw[0] !== "'")) {
            return null;
        }

        return $this->parseQuotedEnvironmentValue($raw[0], substr($raw, 1), $contents, $lineStarts, $index);
    }

    /**
     * @return array{0: string, 1: string}|null
     */
    private function splitEnvironmentAssignment(string $line): ?array
    {
        $trimmed = trim($line);
        if ($trimmed === '' || str_starts_with($trimmed, '#')) {
            return null;
        }
        if (preg_match('/^export\s+(.*)$/', $trimmed, $export) === 1) {
            $trimmed = trim($export[1]);
        }
        if (preg_match('/^([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)$/', $trimmed, $matches) !== 1) {
            return null;
        }

        return [$matches[1], $matches[2]];
    }

    /**
     * Scan only each newly appended line for a closer so a large unterminated
     * quote stays linear. Stop after FALLBACK_QUOTE_MAX_LINES or
     * FALLBACK_QUOTE_MAX_BYTES and treat the assignment as unterminated.
     *
     * @param  list<int>  $lineStarts  the offset each line starts at, from lineStarts()
     * @return array{0: list<string>, 1: int}|null
     */
    private function parseQuotedEnvironmentValue(string $quote, string $body, string $contents, array $lineStarts, int $index): ?array
    {
        // A quote that closes on its own line is the single-line pass's to read.
        if ($this->closingQuoteOffset($body, $quote) !== null) {
            return null;
        }

        $count = count($lineStarts);
        $value = $body;
        $bytes = strlen($body);
        $escapePending = $this->endsWithUnescapedBackslash($body);

        for ($consumed = 1; $consumed <= self::FALLBACK_QUOTE_MAX_LINES; $consumed++) {
            $next = $index + $consumed;
            if ($next >= $count) {
                return null;
            }

            $line = $this->lineAt($contents, $lineStarts[$next]);
            $bytes += 1 + strlen($line);
            if ($bytes > self::FALLBACK_QUOTE_MAX_BYTES) {
                return null;
            }

            $start = $escapePending ? 1 : 0;
            $closed = $this->closingQuoteOffset($line, $quote, $start);
            $value .= "\n".$line;
            if ($closed !== null) {
                $prefix = strlen($value) - strlen($line);
                $inner = substr($value, 0, $prefix + $closed);

                return [[$this->unescapeEnvironmentValue($quote, $inner), $inner], $consumed];
            }

            $escapePending = $this->endsWithUnescapedBackslash($line);
        }

        return null;
    }

    /**
     * The first unescaped quote at or after $start. The search jumps between
     * backslashes and quotes with strcspn(), over whole backslash runs with strspn(),
     * and gives up after
     * FALLBACK_QUOTE_MAX_BYTES, so a huge line of backslashes stays cheap.
     */
    private function closingQuoteOffset(string $body, string $quote, int $start = 0): ?int
    {
        $limit = min(strlen($body), $start + self::FALLBACK_QUOTE_MAX_BYTES);
        $i = $start;
        while ($i < $limit) {
            $i += strcspn($body, '\\'.$quote, $i, $limit - $i);
            if ($i >= $limit) {
                return null;
            }
            if ($body[$i] === '\\') {
                // A run of backslashes escapes the character after it when it is odd.
                $run = strspn($body, '\\', $i, $limit - $i);
                $i += $run + $run % 2;

                continue;
            }

            return $i;
        }

        return null;
    }

    private function endsWithUnescapedBackslash(string $body): bool
    {
        return (strlen($body) - strlen(rtrim($body, '\\'))) % 2 === 1;
    }

    /**
     * One left-to-right pass, so an escaped backslash is never read again. Single
     * quotes only unescape \'; double quotes unescape what phpdotenv does: \", \\, \$
     * and \f, \n, \r, \t, \v. Any other backslash is kept.
     */
    private function unescapeEnvironmentValue(string $quote, string $value): string
    {
        if ($quote === "'") {
            return str_replace("\\'", "'", $value);
        }

        // strtr() replaces left to right, never rereading a replacement.
        return strtr($value, self::DOTENV_DOUBLE_QUOTED_ESCAPES);
    }
}
