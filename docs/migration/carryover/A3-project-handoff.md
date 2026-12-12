# A3 migration handoff

## Remote resume

Start from the GitHub branch **work**. Read the [agent instructions](../../../AGENTS.md), [migration board](../../../MIGRATION.md#7-task-board), [architecture rules](../../../RULES.md), and [project handoff](../../../HANDOFF.md). Use the current task cards and lane logs to confirm readiness and ownership before editing.

**Resume [U08](../tasks/U08.md) in the shared checkout.** Commit 778a977fb has the tested Preferences dialog, themes, command shortcut editor, first-run import improvements and timeline-range transform toggle. Inventory remaining LibreSprite profile settings against data/pref.xml and the keyboard XML readers, then add fixtures for the mappings. U12 waits for U08 and owns native interactive acceptance. U04, U05, U06 and U09 are complete. See the [project handoff](../../../HANDOFF.md) for verification.

[U02](../tasks/U02.md), [A01](../tasks/A01.md), [A07](../tasks/A07.md), and [P07](../tasks/P07.md) are Done. The plan, task cards, and verification notes are tracked on work. Rebuild locally using the pinned Rust toolchain. The handoff requires no local build output or carryover patches.

Follow the shared-checkout claim protocol and five-minute status updates in MIGRATION.md. Log focused and integration test results, retest the committed result, and request A4 review when done.

## Earlier checkpoint

The following notes describe an earlier handoff. Use the remote resume section and current task cards for today's status.

Resume in the shared LibreSprite checkout on branch `work`. The implementation base at handoff was `65c5a9630`. Start with [MIGRATION.md](../../../MIGRATION.md), [HANDOFF.md](../../../HANDOFF.md), and [RULES.md](../../../RULES.md). Recheck the task cards and agent logs before assuming any status below is current.

A3 released all write paths and holds no active claims. U02 was inspected and left Available. It has no A3 source edits. The A3 session stopped at the user's request. A1 is the backup for integration coordination, and a successor should acknowledge the handoff in its own status log before claiming work.

## Integrated work

| Task | Commit | Verification |
| --- | --- | --- |
| [A03](../tasks/A03.md) palette formats | `0f6a40096` | 34 codec tests, including nine palette regressions. |
| [A04](../tasks/A04.md) sprite sheets | `4649d377e` | 18 studio tests and 12 added live LibreSprite comparisons. |
| [A05](../tasks/A05.md) CLI parity | `a5300c29e` | 22 studio tests and 10 added live LibreSprite comparisons. The two known ASE palette differences remain under A01. Startup palette selection and the interactive script shell have explicit release dispositions. |
| [A10](../tasks/A10.md) content-based import | `d69d8449b` | 56 tests, including the desktop file-open path. 40 of 44 LibreSprite outcomes matched. PPM and the existing raster decoder differences are documented. |
| [U01](../tasks/U01.md) frontend foundation | `348e86429` | 367 all-feature workspace tests passed on the pre-integration validation export, with one existing ignored child harness. The final commit passed 35 UI/studio tests and browser WebAssembly compilation with A1's integrated engine commits. |

See the [A3 log](../status/A3.md) for the exact verification contexts and independent-review requests. U01 moved the native desktop, canvas, profile and texture benchmark to `crates/pixelee-ui`. Menus, shortcuts and the toolbar now share its command table. Interactive platform acceptance remains under U12.

## Remaining base work

| Lane | Resume point |
| --- | --- |
| A1 engine | E06, E09, E10, E11, E12 and E15 have implementation commits on `work`. Their task cards still need the owner's integration evidence and closure. U01's final native tests passed with those commits. E14 is ready once its write paths are free. A3 already acknowledged the request to reserve and update the editor manifest and lockfile in the E14 scope. |
| A2 formats and scripting | A01 remains claimed and has a stalled log. Confirm the writer stopped or the owner released the scope before following the takeover protocol. A02 waits for E10 to be marked Done. A07 is ready once claimed. A08 and A09 depend on A07. |
| A3 frontend | Start U02 toolbox and context bar after confirming the U01 and E01 cards and path ownership. U03, U04, U07, U08, U09, U10, U11 and U13 also have completed prerequisites at this checkpoint. U05 waits for E11. U06 waits for E09, E10 and E12. U12, U14, U15 and U16 follow their task-card dependencies. |
| A4 testing | Verify A03, A04, A05, A10 and U01 on resume. Next testing cards include T03, T04, T05, T06, T07 and T09. |

The [full board](../../../MIGRATION.md#7-task-board) has the authoritative dependencies for every base and feature-import task. Prioritize the base engine, compatibility and frontends before additional feature imports. F13 desktop build and license verification are complete. Native interactive testing and release cutover are still open.

## Successor checklist

1. Confirm the current branch, staged paths, dirty files, active claims, and peer requests. At handoff, the shared checkout had peer task cards and logs plus local generated files. Preserve them.
2. Use the shared checkout, claim one ready task under the migration lock, and start the five-minute heartbeat helper. Use graphify first to locate Rust and reference code.
3. Update the task card, own lane log and handoff evidence after testing. Coordinate shared manifests, lockfile, CI, and the index. Use the carryover protocol for any existing claim you cannot finish.
