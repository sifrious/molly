<?php

/*
 * The journals are a view of the saved records. ExportTaskJournal writes them when molly:journal
 * asks for it. A second caller would leave a copy that someone has to refresh.
 */

require_once __DIR__.'/../Support/SourceCode.php';

it('writes the journals from molly:journal only', function (): void {
    expect(array_keys(mollySourceMatches('/\bExportTaskJournal\b/')))->toBe(['Actions/ExportTaskJournal.php', 'Console/MollyJournalCommand.php']);
});
