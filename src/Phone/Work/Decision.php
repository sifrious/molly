<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Decision
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.decision';

    private const array CHOICES = ['accepted' => 'You accepted it', 'rejected' => 'You rejected it', 'set_aside' => 'You set it aside'];

    public Stack $body;

    public function __construct(
        array $item,
        array $evidence,
        int $now,
        string $note = '',
        string $answer = '',
        ?string $files = null,
        bool $busy = false,
        public ?string $ref = null,
    ) {
        $this->body = new Stack(match (true) {
            $item['decision'] !== null => self::decided($item, $now, $busy),
            $item['kind'] === 'plan' && $evidence['question'] !== null => self::question($item, $evidence, $answer, $busy),
            $item['kind'] === 'run' => self::run($item, $note, $busy),
            default => self::action($item, $evidence, $files ?? implode("\n", $evidence['files']), $busy),
        });
    }

    private static function decided(array $item, int $now, bool $busy): array
    {
        ['choice' => $choice, 'note' => $note, 'at' => $at] = $item['decision'];

        return [
            new Line(self::CHOICES[$choice].' '.Clock::ago($at, $now).' ago.', 'STRONG'),
            $note ? new LongText($note, true) : null,
            new Button('Reopen', Press::call('decide', 'reopened', $item['key']), ghost: true, disabled: $busy),
        ];
    }

    private static function question(array $item, array $evidence, string $answer, bool $busy): array
    {
        ['id' => $step, 'text' => $text, 'help' => $help] = $evidence['question'];

        return [
            new Line($text, 'STRONG'),
            new Field('Answer', Press::set('answer'), $answer, $help, lines: 5),
            new Wrap([
                new Button('Save answer', Press::call('resolve', 'plan', $item['id'], $step), disabled: $busy || trim($answer) === ''),
                self::aside('Set aside', $item, $busy),
            ]),
            self::links($evidence),
        ];
    }

    private static function run(array $item, string $note, bool $busy): array
    {
        return [
            new Field('Note', Press::set('note'), $note, 'Needed when you reject the change. Say what is wrong with it.', lines: 4),
            new Wrap([
                new Button('Accept', Press::call('decide', 'accepted', $item['key']), disabled: $busy),
                new Button('Reject', Press::call('decide', 'rejected', $item['key']), ghost: true, disabled: $busy || trim($note) === ''),
                self::aside('Set aside', $item, $busy),
            ]),
            new Line('Molly saves your decision. It does not apply the change, commit it, or run the loop again.', 'MUTED'),
        ];
    }

    private static function action(array $item, array $evidence, string $files, bool $busy): array
    {
        $action = $item['action'] ?? null;
        $press = Press::call('resolve', $item['kind'], $item['id'], $action);

        return [
            match (true) {
                $action === 'approve' => new Line('Approving records that you accept the change. Molly does not commit it or open a pull request.'),
                $action === 'lock' => new Field('Files the implementation may change', Press::set('files'), $files, 'One path per line. Molly runs the test once before locking it, so this can take a minute.', lines: 4),
                $action === 'retry' && $evidence['retry'] !== null => new Line($evidence['retry']['text']),
                default => null,
            },
            new Wrap([
                match ($action) {
                    'approve' => new Button('Approve', $press, disabled: $busy),
                    'lock' => new Button($busy ? 'Running the test' : 'Lock the test', $press, disabled: $busy, loading: $busy),
                    'retry' => new Button('Retry', $press, disabled: $busy || ! ($evidence['retry']['allowed'] ?? false)),
                    default => null,
                },
                self::aside($item['kind'] === 'ticket' ? 'I have dealt with it' : 'Set aside', $item, $busy),
            ]),
            self::links($evidence),
        ];
    }

    private static function aside(string $label, array $item, bool $busy): Button
    {
        return new Button($label, Press::call('decide', 'set_aside', $item['key']), ghost: true, disabled: $busy);
    }

    private static function links(array $evidence): ?Links
    {
        return $evidence['links'] === [] ? null : new Links($evidence['links']);
    }
}
