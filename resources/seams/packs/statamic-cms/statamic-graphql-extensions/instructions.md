# Statamic GraphQL extensions through the application

Call the application's registered GraphQL extension, not the raw resolver. Supply the query name, arguments, expected result and the registration environment hooks the upstream custom query file includes. Registering a query through the application's GraphQL manager is the seam; calling the resolver directly misses registration, middleware and environment hooks.

Cover the successful query, the unknown query, invalid arguments, the unauthorized token, private fields and the resolver query count. Each case must assert the observable result and the resolver query count, not just that a response was produced.

The good example calls the registered foo query and checks its result and resolver query count. The bad example checks a literal without running the query. Neither direct resolver calls nor fakes establish registration-to-resolver wiring.

## Procedure

1. Record the registered extension's baseline result and resolver query count for every case. Missing registration, malformed arguments and bootstrap exceptions block PRE.
2. Preview the tests. Check that the arguments select the intended behavior, then run the harness and PRE checks against the saved baseline.
3. A person locks the tests through Molly's existing approval path. Pack edits cannot authorize this decision.
4. Change only the approved production files. POST must execute the unchanged tests and contract.
5. Apply the declared negative control in an isolated copy. Its named case must fail for the changed result or query count. Record cleanup and acknowledge the evidence handoff.

This adapter supports noninteractive GraphQL queries. Database fixtures, interactive prompts, external services and file side effects need registered setup, verification and cleanup handlers. Unsupported checks remain pending.

Local files are editable. Markdown explains the work; plan.json selects registered handlers. An edit requires a new plan revision and invalidates prior evidence. Ordinary publishing preserves edits. --force overwrites published files.

## Sources

Source guide: https://linear.app/sifirous/issue/MME-6502
Statamic GraphQL extensions: https://github.com/statamic/cms/blob/15b522fd4513b26bafdafe09b754675d6cb38967/tests/Feature/GraphQL/CustomQueryTest.php#L17-L27
Pinned upstream test: https://github.com/statamic/cms/blob/15b522fd4513b26bafdafe09b754675d6cb38967/tests/Feature/GraphQL/CustomQueryTest.php#L17-L27
