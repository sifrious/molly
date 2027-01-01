# Statamic Search indexes through the Search facade

Call the application's registered search index through Statamic's `Search` facade (`Statamic\Facades\Search`), not by constructing `Statamic\Search\Search` or an index driver by hand. The facade resolves the configured driver, the index manager and the searchable provider through the container, so registration, driver selection and per-site index selection are exercised exactly as the application runs them.

Cover the behavior the guide pins: build a temporary index with searchable content, select the index per site, insert/update/delete, pagination and the empty query, and match the configured driver API. For a remote search contract, use the sandbox engine rather than a live remote service.

The good example builds a temporary index through the `Search` facade and asserts the index is not null. The bad example asserts a literal string without invoking the registered search index, which misses registration and driver wiring. Neither direct construction nor fakes establish the search-to-index wiring.

## Procedure

1. Record the baseline: the configured driver, the index manager and the searchable provider for every case. Missing registration, malformed index configuration and bootstrap exceptions block PRE.
2. Preview the tests. Check that the index, site and query select the intended behavior, then run the harness and PRE checks against the saved baseline.
3. A person locks the tests through Molly's existing approval path. Pack edits cannot authorize this decision.
4. Change only the approved production files. POST must execute the unchanged tests and contract.
5. Apply the declared negative control in an isolated copy. Its named case must fail for the changed index behavior. Record cleanup and acknowledge the evidence handoff.

This adapter supports temporary indexes and the configured driver API. Database fixtures, interactive prompts, external services and file side effects need registered setup, verification and cleanup handlers. Unsupported checks remain pending.

Local files are editable. Markdown explains the work; plan.json selects registered handlers. An edit requires a new plan revision and invalidates prior evidence. Ordinary publishing preserves edits. --force overwrites published files.

## Sources

Source guide: https://linear.app/sifirous/issue/MME-6500
Statamic Search indexes: https://github.com/statamic/cms/blob/15b522fd4513b26bafdafe09b754675d6cb38967/tests/Search/IndexManagerTest.php#L15-L74
Statamic Search facade: https://github.com/statamic/cms/blob/15b522fd4513b26bafdafe09b754675d6cb38967/source/src/Facades/Search.php
Statamic Search: https://github.com/statamic/cms/blob/15b522fd4513b26bafdafe09b754675d6cb38967/source/src/Search/Search.php
