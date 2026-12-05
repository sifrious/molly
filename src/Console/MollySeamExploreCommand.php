<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use Sifrious\Molly\Actions\ProjectSeamGraph;
use Sifrious\Molly\Console\Tui\Profile;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamGraphView;
use Symfony\Component\Console\Output\OutputInterface;

use function Laravel\Prompts\select;

/**
 * A read-only view of the seam graph. In a color terminal it lets you move between sections
 * with the arrow keys; everywhere else it prints every section once, the same each time.
 */
class MollySeamExploreCommand extends Command
{
    use ReportsFailures;

    protected $signature = 'molly:seam-explore
        {--workspace= : Consuming application directory}
        {--revision= : Saved seam revision ID}
        {--seam= : Catalogue seam ID, such as MME-6433}
        {--section= : overview, seam, revision, contract, steps, or review}
        {--width= : Content width from 38 to 96; wider values use 96}
        {--json : Print the view as JSON}';

    protected $description = 'Explore the seam catalogue, packs and one revision without changing them';

    public function handle(ProjectSeamGraph $graph): int
    {
        try {
            $view = SeamGraphView::from($graph->handle($this->option('workspace') ?? base_path(), $this->option('revision')), $this->option('seam'));
            if ($this->option('json')) {
                $this->writeJson($view);

                return self::SUCCESS;
            }
            $sections = SeamExplorerScreen::sections($view);
            $section = $this->option('section');
            if ($section !== null && ! in_array($section, $sections, true)) {
                throw new SeamError('INPUT_INVALID', 'Choose a section this view has: '.implode(', ', $sections).'.', 'section');
            }
            [$profile, $terminal] = $this->profile();
            if ($section !== null || ! $terminal || ! $this->input->isInteractive()) {
                $this->print(SeamExplorerScreen::render($profile, $view, $section));

                return self::SUCCESS;
            }
            while (($choice = select('Section', [...$sections, 'quit'], 'overview', scroll: 8)) !== 'quit') {
                $this->print(SeamExplorerScreen::render($profile, $view, $choice));
            }

            return self::SUCCESS;
        } catch (\Throwable $exception) {
            return $this->reportFailure($exception->getMessage(), ['error' => SeamError::from($exception)->toArray()]);
        }
    }

    /** @return array{0: Profile, 1: bool} The drawing profile, and whether stdout is a color terminal. */
    private function profile(): array
    {
        $detected = app()->bound(Profile::class) ? app(Profile::class) : Profile::detect($this->output);
        $width = $this->option('width');
        if ($width !== null && ! ctype_digit($width)) {
            throw new SeamError('INPUT_INVALID', 'Pass --width as a whole number of columns.', 'width');
        }
        $columns = $width !== null ? (int) $width : ($detected->pretty ? $detected->width : 78);

        return [Profile::pretty($columns, $detected->pretty && $detected->color, $detected->truecolor), $detected->pretty];
    }

    /** @param  list<string>  $lines */
    private function print(array $lines): void
    {
        foreach ($lines as $line) {
            // One column of margin, as the Molly components leave. Written below OutputStyle, as writeJson is, so no style
            // tag in a finding is interpreted and the static output is the same bytes in every terminal.
            $this->output->getOutput()->writeln(rtrim(' '.$line), OutputInterface::OUTPUT_RAW);
        }
    }
}
