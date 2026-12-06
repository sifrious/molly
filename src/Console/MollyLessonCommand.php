<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use Sifrious\Molly\Actions\FindLessons;
use Sifrious\Molly\Seams\SeamError;

use function Laravel\Prompts\info;
use function Laravel\Prompts\note;
use function Laravel\Prompts\table;
use function Laravel\Prompts\warning;

class MollyLessonCommand extends Command
{
    use ReportsFailures;

    protected $signature = 'molly:lesson {subject? : Tarpit check A to G or a catalogue seam ID such as MME-6461. Omit it to list every entry}
        {--revision= : Saved seam revision ID, with --finding}
        {--finding= : Finding key from molly:seam graph --revision, with --revision}
        {--workspace= : Consuming application directory for --revision}
        {--json : Print structured output}';

    protected $description = 'Name the Tuitor lesson for a Tarpit check, a seam or a saved finding, without lesson text or answers';

    public function handle(FindLessons $lessons): int
    {
        try {
            $input = array_filter(['subject' => $this->argument('subject'), 'revision' => $this->option('revision'), 'finding' => $this->option('finding')],
                fn (?string $value): bool => $value !== null);
            if (isset($input['revision']) || isset($input['finding'])) {
                $input['workspace'] = $this->option('workspace') ?? base_path();
            }
            $result = $lessons->handle($input);
        } catch (\Throwable $exception) {
            return $this->reportFailure($exception->getMessage(), ['error' => SeamError::from($exception)->toArray()]);
        }
        if ($this->option('json')) {
            $this->writeJson($result);

            return self::SUCCESS;
        }
        if (! $result['tuitor']['found']) {
            warning('No Tuitor packs folder at '.($result['tuitor']['packs'] ?? 'an unset path').'. Every lesson is unavailable until tuitor keeps its pack. Set MOLLY_TUITOR_PACKS to read another folder.');
        }
        if ($result['finding'] !== null) {
            $finding = $result['finding'];
            info("Finding {$finding['key']} is Tarpit {$finding['code']}".($finding['seam'] === null ? '.' : " in seam {$finding['seam']}."));
            if ($finding['snapshot'] === 'rejected') {
                warning('The seam lesson is unknown: this revision\'s saved snapshot no longer matches its digest, so Molly cannot tell which seam the finding belongs to. Only the Tarpit lesson is listed.');
            }
        }
        $rows = [];
        foreach ($result['subjects'] as $subject) {
            foreach ($subject['lessons'] as $lesson) {
                $rows[] = [$subject['id'], $lesson['pack_id'].'@'.$lesson['version'],
                    $lesson['availability'].($lesson['reason'] === null ? '' : " ({$lesson['reason']})"), $lesson['command']];
            }
        }
        if ($rows !== []) {
            table(['For', 'Pack', 'State', 'Open with'], $rows);
            note('Tuitor has not published these packs yet, so tuitor start opens one only where your local Tuitor already has it.');
        }
        $withheld = [];
        foreach ($result['subjects'] as $subject) {
            if ($subject['status'] === 'withheld') {
                $withheld[$subject['reason']][] = $subject['id'];
            }
        }
        foreach ($withheld as $reason => $ids) {
            note('Withheld: '.implode(', ', $ids).", {$reason}.");
        }
        $unmapped = array_column(array_filter($result['subjects'], fn (array $subject): bool => $subject['status'] === 'unmapped'), 'id');
        if ($unmapped !== []) {
            note(count($unmapped) <= 10 ? 'No Tuitor lesson is mapped for '.implode(', ', $unmapped).'.' : count($unmapped).' entries have no Tuitor lesson. Add --json to list them.');
        }
        note('Run the tuitor command in a new, empty directory outside this project. Molly reads pack identifiers and file hashes only, sends nothing, and records no learning evidence. A passing Molly check is not mastery.');

        return self::SUCCESS;
    }
}
