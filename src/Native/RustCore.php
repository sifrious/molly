<?php

declare(strict_types=1);

namespace Sifrious\Molly\Native;

use Illuminate\Process\Exceptions\ProcessTimedOutException;
use Illuminate\Process\Factory;
use Opis\JsonSchema\Validator;
use Throwable;

/**
 * Calls the optional `molly-core` binary over the molly-core/1 JSON contract.
 *
 * The core is off unless `molly.rust_core.binary` (MOLLY_RUST_CORE) names a binary. A capability
 * the binary does not serve, a binary that is missing, too old, slow, failing or answering with
 * anything the result schema rejects throws RustCoreUnavailable, and the caller runs its PHP
 * implementation. A malformed answer is never read as a result. The contract and its schemas
 * are in resources/contracts/molly-core.
 */
final class RustCore
{
    public const CONTRACT = 'molly-core/1';

    /** @var array<string, array{version: string, capabilities: list<string>}|RustCoreUnavailable> */
    private array $probed = [];

    public function __construct(private readonly Factory $process) {}

    public function binary(): ?string
    {
        $binary = config('molly.rust_core.binary');

        return is_string($binary) && trim($binary) !== '' ? trim($binary) : null;
    }

    public function enabled(): bool
    {
        return $this->binary() !== null;
    }

    /**
     * What doctor reports: disabled, ready, or unavailable with the reason.
     *
     * @return array{state: 'disabled'|'ready'|'unavailable', binary: ?string, version: ?string, capabilities: list<string>, reason: ?string, message: string}
     */
    public function status(): array
    {
        $binary = $this->binary();

        if ($binary === null) {
            return ['state' => 'disabled', 'binary' => null, 'version' => null, 'capabilities' => [], 'reason' => null, 'message' => 'The Rust core is off. Set MOLLY_RUST_CORE to the molly-core binary to opt in.'];
        }

        $probe = $this->probe($binary);

        if ($probe instanceof RustCoreUnavailable) {
            return ['state' => 'unavailable', 'binary' => $binary, 'version' => null, 'capabilities' => [], 'reason' => $probe->reason, 'message' => $probe->getMessage()];
        }

        return ['state' => 'ready', 'binary' => $binary, 'version' => $probe['version'], 'capabilities' => $probe['capabilities'], 'reason' => null, 'message' => 'molly-core '.$probe['version'].' serves '.implode(', ', $probe['capabilities']).'.'];
    }

    /**
     * Run one capability and return its output.
     *
     * @param  array<string, mixed>  $input
     * @return array<string, mixed>
     *
     * @throws RustCoreUnavailable
     */
    public function call(string $capability, array $input): array
    {
        $binary = $this->binary();

        if ($binary === null) {
            throw new RustCoreUnavailable('rust_core_disabled', 'The Rust core is off.');
        }

        $probe = $this->probe($binary);

        if ($probe instanceof RustCoreUnavailable) {
            throw $probe;
        }

        if (! in_array($capability, $probe['capabilities'], true)) {
            throw new RustCoreUnavailable('rust_core_too_old', 'molly-core '.$probe['version'].' does not serve '.$capability.'.');
        }

        $request = json_encode(['contract' => self::CONTRACT, 'capability' => $capability, 'input' => (object) $input], JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES);
        $result = $this->run($binary, ['call'], $request);

        $document = $this->decode($result['output'], 'result');

        if (! is_array($document) || ($document['capability'] ?? null) !== $capability) {
            throw new RustCoreUnavailable('rust_core_malformed', 'molly-core answered for a different capability than the one requested.');
        }

        if ($result['exit'] !== 0 || $document['status'] !== 'ok') {
            $reason = is_array($document['error']) ? ($document['error']['code'].': '.$document['error']['message']) : 'exit code '.$result['exit'];

            throw new RustCoreUnavailable('rust_core_failed', 'molly-core did not return a result ('.$reason.').');
        }

        return $document['output'];
    }

    /** @return array{version: string, capabilities: list<string>}|RustCoreUnavailable */
    private function probe(string $binary): array|RustCoreUnavailable
    {
        if (isset($this->probed[$binary])) {
            return $this->probed[$binary];
        }

        try {
            $this->probed[$binary] = $this->readCapabilities($binary);
        } catch (RustCoreUnavailable $unavailable) {
            $this->probed[$binary] = $unavailable;
        }

        return $this->probed[$binary];
    }

    /** @return array{version: string, capabilities: list<string>} */
    private function readCapabilities(string $binary): array
    {
        if (str_contains($binary, '/') && (! is_file($binary) || ! is_executable($binary))) {
            throw new RustCoreUnavailable('rust_core_binary_missing', $binary.' is not an executable file.');
        }

        $result = $this->run($binary, ['capabilities', '--json'], null);

        if ($result['exit'] !== 0) {
            throw new RustCoreUnavailable('rust_core_too_old', 'molly-core did not list its capabilities (exit code '.$result['exit'].'). Install a build that speaks '.self::CONTRACT.'.');
        }

        $announced = json_decode($result['output'], true);

        if (is_array($announced) && is_string($announced['contract'] ?? null) && $announced['contract'] !== self::CONTRACT) {
            throw new RustCoreUnavailable('rust_core_too_old', 'molly-core speaks '.$announced['contract'].', and this Molly needs '.self::CONTRACT.'.');
        }

        $document = $this->decode($result['output'], 'capabilities');

        return ['version' => $document['core_version'], 'capabilities' => array_column($document['capabilities'], 'id')];
    }

    /**
     * @param  list<string>  $arguments
     * @return array{exit: int, output: string}
     */
    private function run(string $binary, array $arguments, ?string $input): array
    {
        $timeout = config('molly.rust_core.timeout');
        $pending = $this->process->timeout(is_int($timeout) && $timeout > 0 ? $timeout : 10);

        if ($input !== null) {
            $pending = $pending->input($input);
        }

        try {
            $result = $pending->run([$binary, ...$arguments]);
        } catch (Throwable $exception) {
            $code = $exception instanceof ProcessTimedOutException ? 'rust_core_timeout' : 'rust_core_binary_missing';

            throw new RustCoreUnavailable($code, 'molly-core could not run: '.$exception->getMessage());
        }

        return ['exit' => (int) $result->exitCode(), 'output' => $result->output()];
    }

    /**
     * Decode stdout and check it against the contract schema, or throw. Returns the document as an array.
     *
     * @return array<string, mixed>
     */
    private function decode(string $output, string $schema): array
    {
        $object = json_decode($output);
        $path = dirname(__DIR__, 2).'/resources/contracts/molly-core/'.$schema.'.schema.json';
        $rules = json_decode((string) file_get_contents($path));

        if (! is_object($object) || ! (new Validator)->validate($object, $rules)->isValid()) {
            throw new RustCoreUnavailable('rust_core_malformed', 'molly-core printed a '.$schema.' that does not match the '.self::CONTRACT.' schema.');
        }

        return json_decode($output, true, flags: JSON_THROW_ON_ERROR);
    }
}
