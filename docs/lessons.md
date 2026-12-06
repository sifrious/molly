# Tuitor lessons for findings and seams

`molly:lesson` names the Tuitor lesson for a Tarpit check, a catalogue seam, or one saved Tarpit finding. Tuitor is a separate command-line tutor that checks lesson work in a directory of the learner's own. Molly points at a lesson. Tuitor teaches it and keeps the learning record.

```bash
php artisan molly:lesson D
php artisan molly:lesson MME-6461 --json
php artisan molly:lesson --revision=REVISION_ID --finding=ATTEMPT_ID:0
php artisan molly:lesson
```

Without a subject, the command lists every entry. The `molly_lesson` MCP tool takes `subject`, or `revision`, `finding` and `workspace`, and returns the same JSON as `molly:lesson --json`.

## The lesson map

`resources/tuitor/lessons.json` has one entry for each Tarpit check from A to G and one for each of the 155 seams in `resources/seams/catalogue.json`. An entry lists Tuitor packs as `pack_id@version`. An empty entry means no Tuitor lesson covers that check or seam yet, and the result says `unmapped`. Run `php artisan molly:lesson` to see which entries are mapped.

`withheld` names entries that have a Tuitor lesson Molly does not name yet, each with a public reason. Their entry stays empty and the result says `withheld` with that reason, so a withheld seam never reads as one without a lesson. The NativePHP seams `MME-6520`, `MME-6522`, `MME-6536` and `MME-6538` are withheld until the Tuitor content license decision (MME-9020).

For each pack, the map records the digest Molly checked it against: the SHA-256 that Tuitor itself computes for a pack version folder, over the SHA-256 of every file in it. The map holds no lesson text, concept, standard, hint or answer. The result names `map.path` and `map.sha256`, so you can tell which map produced it.

## Reading the result

Each subject has `kind` (`tarpit` or `seam`), `id`, `status` (`mapped`, `unmapped` or `withheld`), `reason` (the public reason for a withheld entry, otherwise `null`) and `lessons`. Each lesson has the pack ID, version, `checked_digest`, `installed_digest`, `availability`, `reason`, `newer_versions` and `command`:

| `availability` | `reason` | Meaning |
| --- | --- | --- |
| `current` | `null` | The local copy of the pack version has the digest Molly checked. |
| `stale` | `PACK_DIGEST_CHANGED` | The local copy differs from the version Molly checked. Check the mapping against it before you rely on it. |
| `unavailable` | `PACK_NOT_INSTALLED` | The packs folder has no copy of this pack version. |
| `unavailable` | `PACK_UNREADABLE` | Molly could not list or read this pack's folder or one of its files, or the packs folder itself. The other packs are still checked, and the command exits 0. |
| `unavailable` | `TUITOR_PACKS_NOT_FOUND` | There is no Tuitor packs folder. The command still names the lesson and exits 0. |

`newer_versions` lists higher versions of the same pack found in the folder. Tuitor does not change a published pack version, so a newer version does not make the checked one stale; it means the map can be checked against the newer version too.

`command` is the Tuitor command that opens the lesson, such as `tuitor start design-patterns-03@1`. Tuitor has not published any pack the map names yet. Until it does, `tuitor start` opens a pack only with a local Tuitor that already has it, and the human output says so under the table. Once a pack is published, Tuitor fetches it from its catalog the first time. Run the command in a new, empty directory outside your project: Tuitor writes starter files and its own workspace into the current directory, and those belong nowhere near your protected tests or production code.

## Where Molly looks for Tuitor

Molly reads the folder in `molly.tuitor.packs`, set with `MOLLY_TUITOR_PACKS`. By default it is `$TUITOR_HOME/packs`, or `~/.tuitor/packs` when `TUITOR_HOME` is not set. An empty `MOLLY_TUITOR_PACKS` or `TUITOR_HOME` counts as not set, as it does for Tuitor. That is where Tuitor keeps each pack version a learner starts by name, and it keeps a copy only after every file matched the catalog's hashes. A folder you name yourself can hold draft packs: there, `current` means the files match the version Molly checked, not that Tuitor published it.

For each pack the result names, Molly lists the version folders and hashes every file of the mapped version. It never decodes or shows a file's contents, so it cannot return lesson text or answers.

## Checking the map against Tuitor

The digests in `packs` were taken from Tuitor packs that are not published yet, and an unpublished pack can still change. Nothing in a normal test run compares them with Tuitor. To re-check the map:

1. Export the packs from a Tuitor source checkout with `git archive`, so untracked and local files stay out, and run the export test against it:

   ```bash
   mkdir -p /tmp/tuitor-export
   git -C /path/to/tuitor archive HEAD seeds/packs | tar -x -C /tmp/tuitor-export
   MOLLY_TUITOR_PACKS_EXPORT=/tmp/tuitor-export/seeds/packs vendor/bin/pest tests/Feature/LessonCommandTest.php --filter=MOLLY_TUITOR_PACKS_EXPORT
   ```

   The test passes when every mapped pack version reads `current`. Without the variable it is skipped. It is also the only test that catches a wrong digest of the right shape.
2. When a pack reads `stale`, read its concepts and standards again before you keep the mapping. Then copy its `installed_digest` from `MOLLY_TUITOR_PACKS=/tmp/tuitor-export/seeds/packs php artisan molly:lesson --json` into `packs`.
3. When Tuitor publishes the mapped packs, remove the "Tuitor has not published these packs yet" note from `MollyLessonCommand::handle()` and the matching sentence from the `MollyLesson` tool description, update the paragraphs on `command` and on approval records on this page, and drop the assertion on that note in `tests/Feature/LessonCommandTest.php`. Molly does not check publication itself, so nothing else will remove the note.

## Lessons from a finding

`--revision` and `--finding` read the [seam graph](seams.md#seam-graph) for that revision. The finding key is the `key` of a `finding` node, `ATTEMPT_ID:POSITION`. Molly takes the finding's Tarpit code and the catalogue seam that the revision's pack implements, and returns the lessons for both. `--workspace` defaults to the application root.

The `finding` object holds the revision, the key, the code, the seam, the finding's `reference` (`accepted` or `rejected`) and `reason` as the graph gives them, the revision's `snapshot` state (`verified` or `rejected`) and `graph_digest`. It leaves out the finding's problem text, file and line.

When the revision's saved snapshot no longer matches its digest, the graph rejects it and projects no link from the revision to its seam. The finding then has `snapshot: rejected`, `seam: null` and the reason `revision_files_unknown`, and only the Tarpit lesson is listed. The human output says the seam lesson is unknown rather than leaving it out without a word.

## What Molly does not do

- Molly sends nothing and needs no account. No source code leaves the machine, and there is no upload option.
- Molly records no learning evidence and keeps no mastery flag. A passing Molly check is engineering evidence, not mastery. Tuitor keeps the learner's attempts and hints.
- Molly does not read Tuitor's approval records. Whether a lesson is published is Tuitor's decision: `tuitor start` with a pack name fetches only published packs, and none of the mapped packs is published yet.
- These are not built yet: a scratch exercise made from the finding's own code, locally generated lessons, and recording assistance, hint, retention or transfer evidence.

## Errors

| Code | Meaning |
| --- | --- |
| `INPUT_INVALID` | A subject was combined with a finding, a finding came without its revision, or an unknown field was sent. |
| `LESSON_MAP_INVALID` | The bundled map is missing, is not a JSON object, or does not cover every Tarpit check and catalogue seam exactly once. Restore it from the Molly release. |
| `LESSON_SUBJECT_UNKNOWN` | The subject is not a Tarpit check from A to G or a catalogue seam ID. |
| `REVISION_UNKNOWN` | No saved seam revision has that ID. Pass the ID `molly:seam plan` returned. |
| `WORKSPACE_INVALID` | `--workspace` is not an existing directory. |
| `WORKSPACE_MISMATCH` | The revision belongs to another workspace. |
| `FINDING_UNKNOWN` | The revision's graph has no finding with that key. |
| `FINDING_CODE_INVALID` | The finding has no Tarpit code from A to G, so no lesson can be chosen. |

Each error exits 1. With `--json`, the error is printed as `{"error": {...}}` in the shape `molly:seam` uses.
