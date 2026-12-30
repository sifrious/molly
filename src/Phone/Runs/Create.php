<?php

namespace Sifrious\Molly\Phone\Runs;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\Tick;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Create
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.runs.create';

    public Stack $content;

    public function __construct(
        string $workspace,
        ?string $nickname = null,
        ?string $prompt = null,
        ?string $issueUrl = null,
        ?string $testPath = null,
        ?string $paths = null,
        bool $allowTestEdits = false,
        ?string $ticket = null,
    ) {
        $this->content = new Stack([
            new Heading('Create task', lede: 'Saving a task does not start execution. Choose a trusted, disposable workspace.'),
            new Field('Nickname, optional', Press::set('nickname'), $nickname, 'Choose a unique name such as hello-endpoint to use in task commands. Use letters, digits, or hyphens, starting with a letter. Molly stores nicknames in lowercase.'),
            new Field('Linear ticket, optional', Press::set('ticket'), $ticket, 'When this task passes verification, Molly tells the hub that this ticket passed.', placeholder: 'MME-123'),
            new Field('What should Molly work on?', Press::set('prompt'), $prompt, 'Describe one small change, or import a GitHub issue below. The imported issue replaces this prompt.', lines: 6),
            new Field('GitHub issue URL, optional', Press::set('issue_url'), $issueUrl, 'Use https://github.com/OWNER/REPOSITORY/issues/NUMBER. Import reads the issue through your signed-in GitHub CLI.', keyboard: 'url'),
            new Field('Workspace directory', Press::set('workspace'), $workspace),
            new Field('Required Pest test file', Press::set('test_path'), $testPath, 'A PHP file under tests/. The implementation writer cannot change this test unless you opt in below.'),
            new Field('Files Molly may change', Press::set('paths'), $paths, 'One repository-relative path per line. Do not include the required Pest test.', lines: 4),
            new Tick('Allow this task to edit the required Pest test', Press::set('allow_test_edits'), $allowTestEdits, 'This weaker trust model is not the default. The journal records the choice.'),
            new Button('Save task', Press::call('store')),
        ]);
    }
}
