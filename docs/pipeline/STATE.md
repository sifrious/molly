# STATE — Molly no-idle handoff

## Essential relations
### AcceptedRequest
| field | type | notes |
|-------|------|-------|
| sequence | integer | deterministic acceptance ordering, assigned by the persistence boundary |
| event | tagged event | immutable enrollment, worker claim request, build binding or refusal, push confirmation, check observation or retry authorization |
| next_worker | optional worker ID | external intent to give work to a newly free worker |
Key: sequence. Source: R1–R14.

## Derived data (computed, never stored)
| name | definition | needed by |
|------|------------|-----------|
| ticket scope and ordering | original accepted enrollment in sequence order | R1, R4 |
| attempts and worker ownership | sequence of accepted claims for each ticket | R1–R3, R6, R8 |
| stage and check progress | accepted events folded over build and check evidence for the current attempt | R2, R5–R7 |
| reservations | declared paths of building, awaiting push, awaiting verification or rework tickets | R4 |
| eligible next ticket | first ready ticket with verified dependencies and no conflicting reservation | R1, R3, R10 |

## Constraints
- C1: An active build belongs to one worker and one attempt.
- C2: A check's attempt, repository, commit and pinned name must all match.
- C3: Verification requires every pinned check.
- C4: In-flight conflicting writes are mutually exclusive across workers.
- C5: A rejected/no-op delivery does not add an accepted request.
