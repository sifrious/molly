# Time behavior through the clock

Freeze the clock with Laravel's test helpers and travel to the exact instants under test. Supply the value under test, the freeze and travel instants and the expected value for each case. Calling a date method directly without freezing the clock misses the boundary behavior.

Define the Expiry value with expires_at. Test one tick before/at/after, timezone conversion and DST. Always restore the clock in afterEach or finally; no sleeps. Pure date values may be constructed directly.

The good example freezes the clock, travels one tick around the boundary, asserts the converted value and restores the clock. The bad example asserts a literal without freezing the clock and sleeps instead of traveling. Neither direct method calls nor fakes establish clock-to-value wiring.

## Procedure

1. Record the baseline behavior for every case. Missing freeze or travel support, malformed instants and bootstrap exceptions block PRE.
2. Preview the generated tests. Check that the freeze and travel instants select the intended behavior, then run the harness and PRE checks against the saved baseline.
3. A person locks the tests through Molly's existing approval path. Pack edits cannot authorize this decision.
4. Change only the approved production files. POST must execute the unchanged tests and contract.
5. Apply the declared negative control in an isolated copy. Its named case must fail for the changed value or conversion. Record cleanup and acknowledge the evidence handoff.

This adapter supports deterministic clock behavior. Real external services, file side effects and unsupported fixtures need registered setup, verification and cleanup handlers. Unsupported checks remain pending.

Local files are editable. Markdown explains the work; plan.json selects registered handlers. An edit requires a new plan revision and invalidates prior evidence. Ordinary publishing preserves edits. --force overwrites published files.

## Sources

Source guide: https://linear.app/sifirous/issue/MME-6487
Laravel 12 time testing: https://laravel.com/docs/12.x/testing#time-travel
Laravel 13 time testing: https://laravel.com/docs/13.x/testing#time-travel
Pinned date facade test: https://github.com/laravel/framework/blob/aad74d9d01406901dbb6e359092cf5e261b62b09/tests/Support/DateFacadeTest.php#L33-L45
