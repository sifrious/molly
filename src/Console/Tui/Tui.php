<?php

namespace Sifrious\Molly\Console\Tui;

use Symfony\Component\Console\Output\OutputInterface;

/**
 * Draws the Molly components on an output. Each method writes one block with a blank line
 * before it, so a command reads as a short sequence of sections. A command gets a Tui only
 * when the Profile is pretty; otherwise it prints what it always printed.
 */
final class Tui
{
    public function __construct(public readonly Profile $profile, private readonly OutputInterface $output) {}

    /** The wordmark and tagline. Commands print it once, at the top. */
    public function banner(): void
    {
        $this->block(Wordmark::render($this->profile), blank: false);
    }

    /** The one-line mark for report commands. */
    public function header(string $section): void
    {
        $this->block([Wordmark::header($this->profile, $section)], blank: false);
    }

    public function divider(?string $label = null): void
    {
        $this->block(Divider::render($this->profile, $label));
    }

    /** @param  list<StatusRow>  $rows */
    public function rows(array $rows): void
    {
        $this->block(StatusRow::list($this->profile, $rows), blank: false);
    }

    /** @param  list<array{0: string, 1: string, 2?: Status}>  $rows */
    public function panel(array $rows, ?string $title = null): void
    {
        $this->block(Panel::render($this->profile, $rows, $title), blank: $title !== null);
    }

    /**
     * @param  list<string>  $headers
     * @param  list<list<string>>  $rows
     */
    public function table(array $headers, array $rows): void
    {
        $this->block(WrappedTable::render($this->profile, $headers, $rows), blank: false);
    }

    public function callout(Status $status, string $message, ?string $title = null): void
    {
        $this->block(Callout::render($this->profile, $status, $message, $title));
    }

    /** @param  list<Step>  $steps */
    public function steps(array $steps): void
    {
        $this->block(Steps::render($this->profile, $steps), blank: false);
    }

    /** @param  list<string>  $details */
    public function summary(Status $status, string $headline, array $details = []): void
    {
        $this->block(Summary::render($this->profile, $status, $headline, $details));
    }

    public function blank(): void
    {
        $this->output->writeln('', OutputInterface::OUTPUT_RAW);
    }

    /** @param  list<string>  $lines */
    private function block(array $lines, bool $blank = true): void
    {
        if ($lines === []) {
            return;
        }

        if ($blank) {
            $this->blank();
        }

        foreach ($lines as $line) {
            // One column of margin, as Laravel Prompts leaves.
            $this->output->writeln(rtrim(' '.$line), OutputInterface::OUTPUT_RAW);
        }
    }
}
