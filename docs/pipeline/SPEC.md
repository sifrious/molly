# SPEC — Molly no-idle handoff

## Purpose
Let operators dispatch independent tickets while previous tickets are waiting for verification, without losing the protection of reserved files.

## Requirements
| ID | E/A | Requirement |
|----|-----|-------------|
| R1 | E | When a worker claims work, the system returns the first eligible ticket or reports none. |
| R2 | E | When a current worker reports a build, the system makes that ticket await push. |
| R3 | E | When the prior build frees a worker with eligible work, the system returns its next claim in the same operation. |
| R4 | E | When another ticket overlaps reserved files, the system withholds it from a claim. |
| R5 | E | When every required check passes for the exact current build, the system verifies the ticket. |
| R6 | E | When the system receives a duplicate or outdated build or check, it leaves work unchanged. |
| R7 | E | When a required current check fails, the system holds that ticket for rework while leaving independent work eligible. |
| R8 | E | When concurrent workers claim, the system gives each ticket to at most one worker. |
| R9 | E | When a new process opens saved work, the system preserves prior claims and check decisions. |
| R10 | E | When a confirmed prerequisite is not verified, the system withholds its dependent ticket. |
| R11 | E | When an exact current push is confirmed, the system makes that ticket await verification. |

| R12 | E | When a prepared ticket is claimed, the builder runs the pinned task and workflow in its own attempt. |
| R13 | E | When a build cannot provide scope-checked passing evidence, the worker reports a typed failure without claiming a commit. |
| R14 | E | When a build has passing evidence and an in-scope change, the builder records the exact local commit. |
| R15 | E | A trusted retryable triage decision for the current failed attempt makes it eligible immediately, without releasing reservations. |
| R16 | E | A retry uses new bounded triage evidence without widening scope, changing protected checks, or exceeding three automatic attempts. |
| R17 | E | Multiple worker slots can prepare and verify while one heavyweight local model request is active per configured model slot. |
| R18 | E | An exact current CI batch with all required checks records one atomic result. |

## Out of scope
- Network authentication, receiving or deploying webhooks, pushing commits.
- Automatically discovering write scopes, prerequisite cycles, or provider limits.
- Lease expiry, crash takeover, automatic translation of unknown failure evidence, metrics/feed display and production operation.

## Assumptions
- Workers call the entrypoint from an authorized local adapter that supplies trusted events. One worker identifier has one active build; parallel workers have different IDs.
- Check names and repository identities are normalized and authenticated by caller; named expected checks are fixed at enrollment. A failed check stays reserved until explicit retry or a trusted current retryable triage receipt.
- Reservations cover only declared repository paths; renamed paths require both names in the scope. Enrollment order breaks scheduling ties.

## Vocabulary
- Worker: operator or agent identity with a build slot.
- Ticket: immutable work request with repository, scope, prerequisites and required checks.
- Claim: a worker's ownership of one numbered build attempt.
- Build: the claim's resulting exact repository commit.
- Required check: check name pinned to a ticket; its result is tied to the same attempt, repository and commit.
- Eligible: dependencies verified, state ready and write scope not reserved.
- Reservation: exclusion of overlapping repository paths until verification succeeds, including rework.
