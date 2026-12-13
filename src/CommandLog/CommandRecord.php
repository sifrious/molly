<?php

namespace Sifrious\Molly\CommandLog;

use InvalidArgumentException;

final readonly class CommandRecord
{
    public const string SCHEMA = 'molly.command.v1';

    public const string RESULT_OK = 'ok';

    public const string RESULT_FAILED = 'failed';

    /**
     * @param  array<string, mixed>|null  $sealed
     */
    public function __construct(
        public int $sequence,
        public string $eventId,
        public string $command,
        public string $sentAt,
        public string $machine,
        public ?string $agent,
        public ?string $session,
        public string $item,
        public ?string $ticket,
        public string $result,
        public ?array $sealed,
        public ?string $previousHash,
        public string $hash = '',
    ) {
        if ($this->sequence < 1) {
            throw new InvalidArgumentException('COMMAND_RECORD_INVALID: sequence starts at 1.');
        }
        if (! in_array($this->result, [self::RESULT_OK, self::RESULT_FAILED], true)) {
            throw new InvalidArgumentException('COMMAND_RECORD_INVALID: result must be ok or failed.');
        }
    }

    public function chained(): self
    {
        return new self(
            $this->sequence, $this->eventId, $this->command, $this->sentAt, $this->machine, $this->agent, $this->session,
            $this->item, $this->ticket, $this->result, $this->sealed, $this->previousHash,
            $this->computeHash(),
        );
    }

    public function computeHash(): string
    {
        $fields = $this->toArray();
        unset($fields['hash']);

        return hash('sha256', json_encode($fields, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE));
    }

    /** @param  array<string, mixed>  $data */
    public static function fromArray(array $data): self
    {
        if (($data['schema'] ?? null) !== self::SCHEMA) {
            throw new InvalidArgumentException('COMMAND_RECORD_INVALID: unknown schema.');
        }

        return new self(
            (int) $data['sequence'],
            (string) $data['event_id'],
            (string) $data['command'],
            (string) $data['sent_at'],
            (string) $data['machine'],
            isset($data['agent']) ? (string) $data['agent'] : null,
            isset($data['session']) ? (string) $data['session'] : null,
            (string) $data['item'],
            isset($data['ticket']) ? (string) $data['ticket'] : null,
            (string) $data['result'],
            is_array($data['sealed'] ?? null) ? $data['sealed'] : null,
            isset($data['previous_hash']) ? (string) $data['previous_hash'] : null,
            (string) ($data['hash'] ?? ''),
        );
    }

    /** @return array<string, mixed> */
    public function toArray(): array
    {
        return [
            'schema' => self::SCHEMA,
            'sequence' => $this->sequence,
            'event_id' => $this->eventId,
            'command' => $this->command,
            'sent_at' => $this->sentAt,
            'machine' => $this->machine,
            'agent' => $this->agent,
            'session' => $this->session,
            'item' => $this->item,
            'ticket' => $this->ticket,
            'result' => $this->result,
            'sealed' => $this->sealed,
            'previous_hash' => $this->previousHash,
            'hash' => $this->hash,
        ];
    }

    /** @return array<string, mixed> */
    public function withoutSealed(): array
    {
        $fields = $this->toArray();
        unset($fields['sealed'], $fields['previous_hash'], $fields['hash'], $fields['schema']);

        return $fields;
    }
}
