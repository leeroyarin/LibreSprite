# Pixelee Studio migration plan and coordination

Four agents migrate LibreSprite from C++ to Rust in one shared checkout on the current `work` branch. Three implement, and one (A4) tests and verifies. The [task board](#7-task-board) assigns work and links the independent records agents claim and update. The migration also imports the features of your own aseprite2 fork and the upstream Aseprite features LibreSprite lacks, under the [import rules](#import-rules).

Follow [RULES.md](RULES.md) and the [HANDOFF.md work order](HANDOFF.md#work-order). Use LibreSprite C++ as the compatibility reference through cutover.

## 1. Lanes

Each agent has a home lane. Lanes set who starts what and who to ask, but any agent may take any available task once its own lane has nothing it can start.

| Agent | Lane | Owns by default | First task |
| --- | --- | --- | --- |
| A1 | Engine | `pixelee-core`, `pixelee-editor`, the session edit API, undo, pixel storage, tools logic, editor commands, filters | [F01](docs/migration/tasks/F01.md) |
| A2 | Formats and automation | `pixelee-codecs`, `pixelee-scripting`, CLI batch, sprite sheets, LibreSprite reference fixtures | [A06](docs/migration/tasks/A06.md) |
| A3 | Frontends and infrastructure | `pixelee-ui`, desktop, browser, and Android frontends, rendering speed, CI, benchmarks, licensing, packaging | [F10](docs/migration/tasks/F10.md), then [F06](docs/migration/tasks/F06.md) |
| A4 | Testing and verification | Tests for every feature, option and branch; the [test strategy and coverage matrix](docs/migration/testing.md); verification of finished tasks. Never claims implementation tasks. | [T01](docs/migration/tasks/T01.md) |

Use the lane assigned at launch. If you have no assigned lane, check the four logs and active task owners under the shared lock and claim an unused lane. Start your log with an `ID` entry and a unique session ID. Use that ID with the lane on all claims. A1 backs up A3, A2 backs up A1, A3 backs up A2, and A3 also backs up A4. A3 coordinates integration. The backup takes over coordination when the same handoff checks are met.

### The test lane (A4)

A4 makes sure every piece works, so the implementing lanes can move fast without regressions.

- **What A4 claims.** A4 claims only testing tasks: the T tasks and the test ports S16 and H04. It never claims an implementation task, and it does not fix product code. It sends the failing test to the owner instead.
- **What A4 writes.** New test files under `crates/<crate>/tests/`, the matrices under `docs/migration/coverage/`, and [testing.md](docs/migration/testing.md). Tests inside a source file's `#[cfg(test)]` module belong to that file's owner; A4 sends them the cases. Reference fixtures under `tests/fixtures/reference/` stay with A06.
- **Coverage.** Each feature's options and branches get a matrix row naming a passing test. Use the tools and targets in [testing.md](docs/migration/testing.md#coverage-measurement).
- **Test first.** For a feature still to be built, A4 writes its acceptance rows from the inventory before the implementing task starts. The implementer turns those rows into passing tests.
- **Verification.** When any task becomes `Done`, A4 reruns its checks and compares its options and branches with its tests, as described in [testing.md](docs/migration/testing.md#verifying-finished-tasks). It logs `VERIFIED-<GUID>`, or sends `REQUEST-<GUID>` with the failing case. A failing acceptance check returns the task to `Assistance required`.
- **Priority.** Answer verification first, then the suite for code that changed most recently, then matrices for upcoming work.

### Tools and code discovery

All three agents share one Rust toolchain and one code graph.

- **Install.** Rustup installs the Rust version pinned in `rust-toolchain.toml`. Install graphify with `uv tool install graphifyy` or `pip install graphifyy`, and check it with `graphify --version`. On a new machine, also run `graphify hook install` once in the shared checkout.
- **Build the graph once.** The graph lives in `graphify-out/`, which Git ignores and all agents share. `.graphifyignore` leaves out the vendored `third_party/` libraries. If `graphify-out/graph.json` is missing, build it with `graphify extract . --code-only` and then `graphify cluster-only . --no-label --no-viz`. This takes about two minutes, needs no API key, and indexes both the LibreSprite C++ reference and the Rust crates.
- **Search the graph first.** Before the first grep or source read in a task, ask the graph. Use `graphify query "<question>"` for a topic, `graphify explain "<symbol>"` for one symbol and its neighbors, and `graphify path "<A>" "<B>"` for how two pieces connect. Find both the C++ behavior a task ports, for example `graphify query "how LibreSprite fills an area with the paint bucket"`, and the Rust code it changes. Then read only the lines the graph points to. Use grep for exact text, or for code the graph has not indexed yet. When a result says it was truncated, rerun it with the `--budget` value it suggests, or narrow the question. Read `graphify-out/GRAPH_REPORT.md` only for broad orientation.
- **Keep it current.** The Git hooks update the graph in the background after every commit, branch switch, merge and rebase. After you change code, also run `graphify update .`, which takes about ten seconds, so peers query your current code. Graphify serializes its own rebuilds, so this needs no migration lock. If it refuses because you deleted code and the graph shrank, rerun it with `--force`.

## 2. Shared files and claims

| File | Use |
| --- | --- |
| `docs/migration/tasks/<task>.md` | Source of truth for status, owner, claim ID, write paths, heartbeat, and checkpoint. |
| [A1 log](docs/migration/status/A1.md), [A2 log](docs/migration/status/A2.md), [A3 log](docs/migration/status/A3.md), [A4 log](docs/migration/status/A4.md) | Each agent appends progress and requests to its own log. Read the other logs for addressed requests. |
| [Test strategy](docs/migration/testing.md) and [coverage matrices](docs/migration/coverage/) | How every feature, option and branch is tested, and which tests cover it. A4 maintains them. |
| [Your aseprite2 features](docs/migration/import-own.md) and [upstream Aseprite features](docs/migration/import-upstream.md) | Behaviour specifications for the import tasks. |
| [Carryover folder](docs/migration/carryover/README.md) | Optional recoverable artifacts named in the task checkpoint. |
| [HANDOFF.md](HANDOFF.md) | Architecture status and verified results. Update it with the change when implementation status, a known gap, or verification changes. |

For a self-claim, read the task, its prerequisites and current owners. Under the lock in section 4, re-read the task and verify its prerequisites are `Done` and its candidate paths are free. Check the shared checkout's staged, unstaged, and untracked files. Set `Taken`, your session ID, a fresh GUID as claim ID, and the exact active write paths. Record the current time, next heartbeat deadline, and initial checkpoint. Append a `CLAIM` entry. Path ownership includes overlapping parent directories and child files. Hold one writing claim at a time. A peer can review or take a disjoint scope after acknowledgement.

## 3. Heartbeats, requests, and takeover

Use an actual ISO 8601 time with timezone. Each log entry includes the lane, task ID, unique event ID, and current action. Include the claim ID on task events.

```text
2026-12-05T17:00:00+05:45 | A1-session | F01 | HEARTBEAT-<GUID> | claim <GUID> | Moving the paste command into Session; fixture next
```

- **Every five minutes:** Your heartbeat helper (below) updates the task's last heartbeat and next deadline and appends a progress entry while you hold a claim, including during builds, reviews and assistance. Keep its progress note naming the work, changed paths or evidence, and the exact next step. Check the other logs whenever you update the note and before editing a shared path or interface.
- **Requests:** Send a `REQUEST-<GUID>` to the named peer in your log and in the live agent channel when available. Include the task, affected paths or interface, action needed and timing. The recipient appends an `ACK` referencing the request ID by their next heartbeat, with a response, a time to act, or what is blocking them. Record resolution and any write-scope transfer before editing.
- **Missed deadline:** At five minutes without a heartbeat, the backup or another peer logs `OVERDUE-<GUID>` and pings the owner. A returning owner who still holds the claim posts `MISSED-HEARTBEAT-<GUID>` immediately with the actual timestamp, missed deadline, reason, progress and next step, then updates the card. Each late event has its own ID.
- **Takeover:** If five more minutes pass after the missed deadline without a fresh heartbeat or release, a peer may interrupt or self-claim. Recheck the card and the owner’s log under the lock. Confirm any prior writer running outside the lock has stopped or released the scope. While that is unconfirmed, log `Assistance required` and support the task read-only. Once safe, rotate the claim ID and record `TAKEOVER-<GUID>` with the previous owner, checkpoint, new owner and next heartbeat. A peer offering the task to a third agent asks them to acknowledge and claim it. A returning owner rechecks the claim before writing and sends remaining context to the new owner.

### Heartbeat helper

Run a separate heartbeat helper for every claim, so heartbeats stay on time while you are busy with a long build, test run or edit. The helper is [heartbeat.ps1](docs/migration/heartbeat.ps1). It is a background script, not an AI agent, so it uses no tokens.

1. **Start it** right after your `CLAIM`, as a background process in the shared checkout:

   ```sh
   powershell -NoProfile -ExecutionPolicy Bypass -File docs/migration/heartbeat.ps1 -Lane A1 -Session <session> -Task F01 -ClaimId <claim GUID>
   ```

   - In Claude Code, run it as a background command.
   - In Codex and other tools, use their background-process feature.
   - Use `pwsh` in place of `powershell` on Linux and macOS.
   - Use a subagent only if a tool cannot run background processes, and give it the same job as the script.
2. **Keep the progress note current.** The helper cannot see your work, so you tell it. Overwrite `docs/migration/status/.A1-progress` (with your lane) with one line naming the current work, changed paths or evidence, and the next step. Do this whenever you start a step, and at least every 10 minutes. Git ignores this file, and no lock is needed for it.
3. **What the helper writes.** Every 5 minutes it takes the shared lock, appends a `HEARTBEAT-<GUID>` entry with your claim ID and the note, and moves the task record's last heartbeat and next deadline.
4. **A stale note.** If the note is more than 15 minutes old, the helper appends `STALLED-<GUID>` instead and leaves the deadline alone. The deadline then passes and the missed-deadline and takeover rules above apply. A helper left running by a stuck or ended session therefore cannot keep a task alive.
5. **Stopping it.** The helper exits by itself when the record's claim ID changes or its status leaves `Taken` or `Assistance required`, for example on `Done`, `Carryover needed` or a takeover. Write `STOP` in the note to end it sooner.

You still write every other entry yourself: `CLAIM`, `REQUEST`, `ACK`, `MISSED-HEARTBEAT`, `TAKEOVER`, `CARRYOVER` and `DONE`. Append to your log under the lock with a shell command such as `Add-Content -Encoding utf8`, and never rewrite the log with an editor, because the helper appends to the same file. If your log has no helper entry for more than 5 minutes, the helper has died: post `MISSED-HEARTBEAT-<GUID>` and restart it.

## 4. One shared checkout

- Verify the checkout, branch, `HEAD`, index and working changes at startup and before shared Git operations. Stay within the paths you claimed. Ask the owner for a specific change or an acknowledged scope transfer. Use task-specific Cargo target and fixture output locations.
- A3 serializes changes to root and crate manifests, `Cargo.lock`, shared CI, `HANDOFF.md` and the Git index. Reserve shared module declarations with their owners. Review the staged diff before committing. Commit only the intended paths or hunks, preserving unrelated staged work. Avoid broad staging, checkout, reset, stash and workspace-wide format writes in the shared checkout. If Git holds its own lock, wait and inspect the owning operation.
- Before each short source or status write, acquire the shared lock, confirm your current claim and active paths, and keep the lock through the write. Register the exact scope and handle of any longer shared writer before launching it. Heartbeat while it runs. A takeover clears its scope after confirming the writer has stopped. Use bounded calls for Git and graph updates as well.

Run this wrapper in PowerShell from the shared checkout. The common Git directory gives every agent the same lock, including agents using an exception worktree. If it is busy, retry the short operation after the current writer finishes. The operating system releases the handle when the process exits.

```powershell
function Invoke-MigrationWrite {
    param([Parameter(Mandatory)][scriptblock]$Action)
    $gitDir = git rev-parse --path-format=absolute --git-common-dir
    if ($LASTEXITCODE -ne 0) { throw 'Run this inside the migration repository.' }
    $lockPath = Join-Path $gitDir 'pixelee-migration.lock'
    $lock = [IO.File]::Open($lockPath, 'OpenOrCreate', 'ReadWrite', 'None')
    try { & $Action } finally { $lock.Dispose() }
}
```

While holding the lock, save a complete revised task record to a uniquely named sibling temporary file, then replace the record with `[IO.File]::Replace($tempPath, $taskPath, [NullString]::Value)`. Keep builds, tests, and waits outside the short write lock.

Read status records and append logs in the shared checkout even when using an exception worktree. Follow [AGENTS.md](AGENTS.md) for graphify and commit trailers.

## 5. Exception worktrees

1. Log the concrete reason, scope, base SHA, unique `codex/` task branch and intended merge target. Notify the other agents and keep the task record in the shared checkout.
2. Run the focused parity checks and applicable build/test checks in the exception worktree. Commit the tested change and record the tested SHA and results. Before merging, A3 checks the current target, index, and any overlap with ongoing work. Resolve conflicts with the affected owners and retest the candidate after changes from conflict resolution.
3. Merge the tested candidate into the agreed target when the checkout can safely accept it. Verify the tested tip is in the merged history and the worktree is clean. Remove it with normal `git worktree remove`. Keep a branch or commit reference for recovery.
4. Rerun the focused checks and applicable integration/parity checks on the merged checkout. Record the merged SHA and results. If a check fails, keep the task open, repair it with the owners and rerun the checks.

**Before your session pauses.** An agent session often stops between turns, for example while it waits for the user or for its host to wake it. A paused session cannot update its note, so the helper reports it as stalled and a peer must wait out the deadline to take over. Before you end a turn or wait without a running job, either finish the task or mark it `Carryover needed` with a current checkpoint and release its write scope, as in section 6. Claim again when you resume.

## 6. Carryover at 15% remaining

As soon as the host reports **15% or less** remaining tokens or usable credits, stop starting work. Finish or stop active writers, update the checkpoint, mark `Carryover needed` under the lock, and release the write scope. Log a `CARRYOVER-<GUID>` entry and notify the backup and A3. A peer may immediately claim a released task.

Record the checkout or worktree, base SHA, task commits, changed tracked and untracked files, current test results, open requests, last safe state, and exact next step. Leave unfinished files recoverable and name them in the record. If a separate artifact is needed, save only the task's changes and account for untracked files. A patch made from tracked diffs omits untracked files. Preserve the original work until the successor verifies recovery.

If budget is hidden, record `Budget visibility unavailable` and keep the checkpoint current at each heartbeat. Use a visible usage warning or impending session stop to trigger carryover.

## 7. Task board

| Status | Meaning |
| --- | --- |
| Available | Unclaimed and eligible once its prerequisites are Done and its paths are free. |
| Taken | One session owns the claim and is reporting progress. |
| Assistance required | The owner needs a named action or decision. A current owner keeps its heartbeat and any reserved files. |
| Carryover needed | The prior owner recorded the checkpoint and released its write scope. |
| Done | The integrated result meets the task’s acceptance checks and its evidence is recorded. |

Prefer ready tasks in your lane. When none are ready, answer requests, plan a test or interface, or self-claim another lane’s ready work. Fixture capture, parity inventory, license resolution, and benchmark preparation can proceed alongside engine work.

| ID | Task | Lane | Depends |
| --- | --- | --- | --- |
| [F01](docs/migration/tasks/F01.md) | Establish the shared session edit API | A1 | — |
| [F02](docs/migration/tasks/F02.md) | Extract the editor library and shared tools | A1 | F01 |
| [F03](docs/migration/tasks/F03.md) | Tiled pixel storage and region-based undo | A1 | F02, F12 |
| [F04](docs/migration/tasks/F04.md) | Typed model fields and stable layer IDs | A1 | F09, F06, F07, F08 |
| [F05](docs/migration/tasks/F05.md) | Format registry and byte-based Pixly | A2 | F04 |
| [F06](docs/migration/tasks/F06.md) | Add Clippy, desktop tests, and license reporting to CI | A3 | — |
| [F07](docs/migration/tasks/F07.md) | Resolve release dependency licensing | A3 | F06 |
| [F08](docs/migration/tasks/F08.md) | Benchmarks for painting, compositing, upload, codecs | A3 | — |
| [F09](docs/migration/tasks/F09.md) | Implement dirty-region rendering and saved revisions | A3 | F03, F08 |
| [F10](docs/migration/tasks/F10.md) | C++ parity inventory | A3 | — |
| [F11](docs/migration/tasks/F11.md) | Pixly recovery after process termination | A2 | F05 |
| [F12](docs/migration/tasks/F12.md) | Route batch and scripting writes through the shared editor | A2 | F02, A06 |
| [F13](docs/migration/tasks/F13.md) | License-compatible desktop window and rendering stack | A3 | F07, F09 |
| [E01](docs/migration/tasks/E01.md) | Brush engine | A1 | F02, F03, F11 |
| [E02](docs/migration/tasks/E02.md) | Inks | A1 | E01 |
| [E03](docs/migration/tasks/E03.md) | Line, shape, fill, and spray tools | A1 | E01 |
| [E04](docs/migration/tasks/E04.md) | Symmetry and tiled-mode drawing | A1 | E01 |
| [E05](docs/migration/tasks/E05.md) | Selection model and selection tools | A1 | F02, F03, F11 |
| [E06](docs/migration/tasks/E06.md) | Move and transform | A1 | E05 |
| [E07](docs/migration/tasks/E07.md) | Layer commands | A1 | F04, F11 |
| [E08](docs/migration/tasks/E08.md) | Frame, cel, and tag commands | A1 | F04, F11 |
| [E09](docs/migration/tasks/E09.md) | Sprite commands | A1 | F04, E05 |
| [E10](docs/migration/tasks/E10.md) | Color modes and quantization | A1 | F04, F11 |
| [E11](docs/migration/tasks/E11.md) | Palette commands | A1 | F04, F11 |
| [E12](docs/migration/tasks/E12.md) | Filters | A1 | F03, E05, F11 |
| [E13](docs/migration/tasks/E13.md) | Clipboard | A1 | E05 |
| [E14](docs/migration/tasks/E14.md) | Paste text | A1 | E13, F07 |
| [E15](docs/migration/tasks/E15.md) | Custom brushes | A1 | E01, E05 |
| [A01](docs/migration/tasks/A01.md) | ASE round-trip for edited files | A2 | F04, F11 |
| [A02](docs/migration/tasks/A02.md) | Animated and remaining raster formats | A2 | F05, E10 |
| [A03](docs/migration/tasks/A03.md) | Palette file formats | A2 | F05, F11 |
| [A04](docs/migration/tasks/A04.md) | Sprite sheet import and export parity | A2 | F05, F11 |
| [A05](docs/migration/tasks/A05.md) | CLI parity | A2 | A04 |
| [A06](docs/migration/tasks/A06.md) | LibreSprite reference fixture matrix | A2 | — |
| [A07](docs/migration/tasks/A07.md) | Scripting data API parity | A2 | F02, F04, F11, F12 |
| [A08](docs/migration/tasks/A08.md) | Persistent scripting thread and resident script environments | A2 | A07, A09, U01, F05 |
| [A09](docs/migration/tasks/A09.md) | Resolve scripting host API parity | A2 | A07 |
| [A10](docs/migration/tasks/A10.md) | Resolve content-based image import | A2 | F05, F11 |
| [A11](docs/migration/tasks/A11.md) | Script dialogs | A2 | A08, U01 |
| [A12](docs/migration/tasks/A12.md) | Grouped script undo with step and action levels | A2 | A08, A11 |
| [A13](docs/migration/tasks/A13.md) | Script tools API | A2 | A08 |
| [A14](docs/migration/tasks/A14.md) | Script file formats | A2 | A08 |
| [A15](docs/migration/tasks/A15.md) | Scripts menu, install, boot scripts and extensions | A2 | A08, A14 |
| [U01](docs/migration/tasks/U01.md) | `pixelee-ui` crate, desktop module split, command dispatch | A3 | F02, F11, F13 |
| [U02](docs/migration/tasks/U02.md) | Toolbox and context bar | A3 | U01, E01 |
| [U03](docs/migration/tasks/U03.md) | Timeline panel | A3 | U01, E08 |
| [U04](docs/migration/tasks/U04.md) | Layers panel | A3 | U01, E07 |
| [U05](docs/migration/tasks/U05.md) | Palette panel, palette editor, color selectors | A3 | U01, E11 |
| [U06](docs/migration/tasks/U06.md) | Dialogs | A3 | U01, E09, E10, E12, A04 |
| [U07](docs/migration/tasks/U07.md) | View: zoom, scroll, grid, preview, tabs | A3 | U01, F09 |
| [U08](docs/migration/tasks/U08.md) | Preferences, shortcuts, themes | A3 | U01 |
| [U09](docs/migration/tasks/U09.md) | Desktop file workflows | A3 | U01, F05 |
| [U10](docs/migration/tasks/U10.md) | Browser frontend | A3 | U01, F11 |
| [U11](docs/migration/tasks/U11.md) | Android frontend | A3 | U01, F11 |
| [U12](docs/migration/tasks/U12.md) | Native runtime checks on Windows, macOS, Linux | A3 | U01, U02, U03, U04, U05, U06, U07, U08, U09 |
| [U13](docs/migration/tasks/U13.md) | Packaging and product identity | A3 | F07, F11 |
| [U15](docs/migration/tasks/U15.md) | Resolve application and host command parity | A3 | U01, U09, E05, E08, U10, U11 |
| [U16](docs/migration/tasks/U16.md) | Resolve layout and overlay command parity | A3 | U02, U03, U07 |
| [U14](docs/migration/tasks/U14.md) | Verify Rust cutover and preserve the C++ fallback | A3 | All other tasks, including F13 |

The tables below add the test lane and the imported features. The implementing lanes take import tasks after their prerequisites are `Done`, in the same order as the gates below. Most import tasks need the shared edit path, stable layer IDs and the new UI crate first.
Testing:

| ID | Task | Lane | Depends |
| --- | --- | --- | --- |
| [T01](docs/migration/tasks/T01.md) | Test strategy, coverage tooling and baseline | A4 | — |
| [T02](docs/migration/tasks/T02.md) | pixelee-core behaviour and property suite | A4 | T01 |
| [T03](docs/migration/tasks/T03.md) | pixelee-codecs suite | A4 | T01 |
| [T04](docs/migration/tasks/T04.md) | pixelee-studio session, batch, atlas and CLI suite | A4 | T01 |
| [T05](docs/migration/tasks/T05.md) | pixelee-scripting suite | A4 | T01 |
| [T06](docs/migration/tasks/T06.md) | pixelee-editor suite | A4 | T01, F02 |
| [T07](docs/migration/tasks/T07.md) | UI interaction suite | A4 | T01, U01 |
| [T08](docs/migration/tasks/T08.md) | Acceptance matrix: Smart Objects and multi-cel editing | A4 | T01 |
| [T09](docs/migration/tasks/T09.md) | Acceptance matrix: Six Surface and Model Studio | A4 | T01 |
| [T10](docs/migration/tasks/T10.md) | Acceptance matrix: versions, recorder and UI test server | A4 | T01 |
| [T11](docs/migration/tasks/T11.md) | Acceptance matrix: upstream features | A4 | T01 |

Your aseprite2 features:

| ID | Task | Lane | Depends |
| --- | --- | --- | --- |
| [S01](docs/migration/tasks/S01.md) | Six Surface: face table, axes, layout maths, name matching | A2 | — |
| [S02](docs/migration/tasks/S02.md) | Six Surface: sampling, Base clip, symmetric fallback, depth decode | A2 | S01 |
| [S03](docs/migration/tasks/S03.md) | Six Surface: carving, links, depth sculpt, padding, cache | A2 | S02 |
| [S04](docs/migration/tasks/S04.md) | Six Surface: raymarcher, camera, lighting, styles, normal and depth maps | A2 | S03 |
| [S05](docs/migration/tasks/S05.md) | Six Surface: cutouts, outline, shades, grid lines, multi-object depth | A2 | S04 |
| [S06](docs/migration/tasks/S06.md) | Six Surface: setup, Easy variants, single-layer and legacy migration | A1 | S01, P03, P15, F02 |
| [S07](docs/migration/tasks/S07.md) | Six Surface: Iso bake and OBJ, MTL and PNG export | A2 | S05, S06 |
| [S08](docs/migration/tasks/S08.md) | Six Surface: objects, groups, metadata, bands, priority | A1 | S06 |
| [S09](docs/migration/tasks/S09.md) | Six Surface: Keep/Stretch, linked dimensions, block layout, unify | A1 | S08 |
| [S10](docs/migration/tasks/S10.md) | Six Surface: depth tools, depth ink, generate from Base | A1 | S06, E01 |
| [S11](docs/migration/tasks/S11.md) | Six Surface: ghost hints and auto-align | A1 | S06, S08 |
| [S12](docs/migration/tasks/S12.md) | Six Surface: headless actions, state JSON and script bindings | A2 | S07, S09, S10, S11, H01 |
| [S13](docs/migration/tasks/S13.md) | Six Surface: studio shell and multi-editor layout | A3 | U01, U07 |
| [S14](docs/migration/tasks/S14.md) | Six Surface: panel headers, column link, grid, symmetry, flip, anim link | A3 | S13 |
| [S15](docs/migration/tasks/S15.md) | Six Surface: fields pane, preview widget, pop-out, preferences | A3 | S13, S05 |
| [S16](docs/migration/tasks/S16.md) | Six Surface: UI test port | A4 | S14, S15, H03 |
| [M01](docs/migration/tasks/M01.md) | Model Studio: GLB loading and validation, textures, skins, animation sampling | A2 | — |
| [M02](docs/migration/tasks/M02.md) | Model Studio: rasteriser, sRGB, lights, shadows, ground catcher | A2 | M01 |
| [M03](docs/migration/tasks/M03.md) | Model Studio: shades, outline, fit, turntable, motion keys | A2 | M02 |
| [M04](docs/migration/tasks/M04.md) | Model Studio: project persistence, scene JSON, configs, undo re-sync | A2 | M01, P03 |
| [M05](docs/migration/tasks/M05.md) | Model Studio: UI | A3 | M03, M04, S13 |
| [M06](docs/migration/tasks/M06.md) | Model Studio: bake to a new or active sprite | A1 | M03, M04, F02 |
| [O01](docs/migration/tasks/O01.md) | Smart Objects: property maps and ASE round trip, flag 0x80 | A2 | F04, P03 |
| [O02](docs/migration/tasks/O02.md) | Smart Objects: core layer kind and transform maths | A1 | F04 |
| [O03](docs/migration/tasks/O03.md) | Smart Objects: RotSprite speed and precision changes | A1 | — |
| [O04](docs/migration/tasks/O04.md) | Smart Objects: mapping, cel sync, frame insert and remove, undo-safe ownership | A1 | O02, F01 |
| [O05](docs/migration/tasks/O05.md) | Smart Objects: tag-state parser and evaluator | A1 | O04 |
| [O06](docs/migration/tasks/O06.md) | Smart Objects: source provider, cache, paths, status, reload | A1 | O02, F02 |
| [O07](docs/migration/tasks/O07.md) | Smart Objects: place and convert | A1 | O06 |
| [O08](docs/migration/tasks/O08.md) | Smart Objects: lockout and blocked commands | A1 | O02, F02 |
| [O09](docs/migration/tasks/O09.md) | Smart Objects: rotate, flip and Layer Properties transform edits | A1 | O04, F02 |
| [O10](docs/migration/tasks/O10.md) | Smart Objects: source file watcher | A3 | O06, U01 |
| [O11](docs/migration/tasks/O11.md) | Smart Objects: handles and live-preview drag | A3 | O09, O03, C05 |
| [O12](docs/migration/tasks/O12.md) | Smart Objects: Layer Properties panel and tag-state dialog | A3 | O05, O09, U01 |
| [O13](docs/migration/tasks/O13.md) | Smart Objects: script API | A2 | O06, O09, F12 |
| [C01](docs/migration/tasks/C01.md) | Multi-cel: range model, enumeration and linked-cel dedup | A1 | F04 |
| [C02](docs/migration/tasks/C02.md) | Multi-cel: session range edits (move, cut, fill and stroke) in one undo | A1 | C01, E05, E08 |
| [C03](docs/migration/tasks/C03.md) | Multi-cel: shift-wrap, flip and rotate over a range | A1 | C01, C02 |
| [C04](docs/migration/tasks/C04.md) | Multi-cel: move-tool drag state | A1 | C02, E06 |
| [C05](docs/migration/tasks/C05.md) | Multi-cel: render preview overlay and onion-skin isolation | A3 | F09 |
| [C06](docs/migration/tasks/C06.md) | Multi-cel: smart-object targets in multi-cel move | A1 | C04, C05, O04 |
| [C08](docs/migration/tasks/C08.md) | Multi-cel: paint stroke replay across range cels | A1 | C01, E01 |
| [C09](docs/migration/tasks/C09.md) | Multi-cel: moving pixels with mixed locked, hidden or reference layers | A1 | C01, E06 |
| [C10](docs/migration/tasks/C10.md) | Multi-cel: timeline range interaction and status text | A3 | C02, C04, O11, U03 |
| [C12](docs/migration/tasks/C12.md) | Multi-cel: scripted end-to-end parity suite and range script API | A2 | C02, C03, C04, C06, C08, F12 |
| [V01](docs/migration/tasks/V01.md) | Versions: store, manifest, atomic write, scan rebuild, thumbnails | A2 | A01 |
| [V02](docs/migration/tasks/V02.md) | Versions: pixel diff and statistics | A2 | — |
| [V03](docs/migration/tasks/V03.md) | Versions: editor commands and restore | A1 | V01, U01 |
| [V04](docs/migration/tasks/V04.md) | Versions: Save Version dialog and History window | A3 | V02, V03 |
| [R01](docs/migration/tasks/R01.md) | Recorder: schema, session folder, pruning, event log, screenshot worker | A2 | — |
| [R02](docs/migration/tasks/R02.md) | Recorder: editor observer stream and undo labels | A1 | F02 |
| [R03](docs/migration/tasks/R03.md) | Recorder: studio wiring, Mark a Problem, preferences | A3 | R01, R02, U01 |
| [H01](docs/migration/tasks/H01.md) | UI test harness: document-state JSON and headless CLI output | A2 | F02 |
| [H02](docs/migration/tasks/H02.md) | UI test harness: file-protocol test server | A3 | H01 |
| [H03](docs/migration/tasks/H03.md) | UI test harness: input injection, widget tree, screenshots | A3 | H02, U01 |
| [H04](docs/migration/tasks/H04.md) | UI test harness: port the UI test scripts | A4 | H03, R03, V04 |

Upstream Aseprite features (clean-room):

| ID | Task | Lane | Depends |
| --- | --- | --- | --- |
| [P01](docs/migration/tasks/P01.md) | Upstream: ASE fixture corpus from the spec and round-trip harness | A2 | A06 |
| [P02](docs/migration/tasks/P02.md) | Upstream: keep unknown chunks, cel extra, uncompressed save | A2 | P01, A01 |
| [P03](docs/migration/tasks/P03.md) | Upstream: user data on every object and typed properties | A2 | P01, F04 |
| [P04](docs/migration/tasks/P04.md) | Upstream: ping-pong reverse, tag repeat, playback order | A1 | P03 |
| [P05](docs/migration/tasks/P05.md) | Upstream: pixel ratio and grid in the sprite | A2 | P01, F04 |
| [P06](docs/migration/tasks/P06.md) | Upstream: non-square pixel display and export | A3 | P05, U07 |
| [P07](docs/migration/tasks/P07.md) | Upstream: Addition, Subtract and Divide blend modes | A1 | F04 |
| [P08](docs/migration/tasks/P08.md) | Upstream: layer group model and composition | A1 | P01, F04 |
| [P09](docs/migration/tasks/P09.md) | Upstream: layer groups in the timeline | A3 | P08, U04 |
| [P10](docs/migration/tasks/P10.md) | Upstream: cel z-index | A1 | P08 |
| [P11](docs/migration/tasks/P11.md) | Upstream: reference layers and Paste Special as reference | A1 | P08, E13 |
| [P12](docs/migration/tasks/P12.md) | Upstream: layer UUIDs and external-files chunk | A2 | P01, F04 |
| [P13](docs/migration/tasks/P13.md) | Upstream: color profile model and codec | A2 | P01, F05 |
| [P14](docs/migration/tasks/P14.md) | Upstream: assign and convert color profiles, color preferences | A3 | P13, U08 |
| [P15](docs/migration/tasks/P15.md) | Upstream: slices in core and codec | A2 | P03 |
| [P16](docs/migration/tasks/P16.md) | Upstream: slice tool and slice properties | A3 | P15, U02 |
| [P17](docs/migration/tasks/P17.md) | Upstream: slice export and slice CLI options | A2 | P15, P29 |
| [P18](docs/migration/tasks/P18.md) | Upstream: tilesets in core and codec | A2 | P03 |
| [P19](docs/migration/tasks/P19.md) | Upstream: tilemap editing, Draw Tiles and manual Draw Pixels | A1 | P18, E01 |
| [P20](docs/migration/tasks/P20.md) | Upstream: tilemap Auto and Stack modes | A1 | P19 |
| [P21](docs/migration/tasks/P21.md) | Upstream: tileset panel, tile copy and paste, Export Tileset | A3 | P19, U01 |
| [P22](docs/migration/tasks/P22.md) | Upstream: gradient tool | A1 | E01 |
| [P23](docs/migration/tasks/P23.md) | Upstream: dithering in color-mode conversion and its CLI flags | A1 | E10 |
| [P24](docs/migration/tasks/P24.md) | Upstream: outline, hue and saturation, brightness and contrast | A1 | E12 |
| [P25](docs/migration/tasks/P25.md) | Upstream: dynamics and stabilizer | A1 | E01, U02 |
| [P26](docs/migration/tasks/P26.md) | Upstream: intersect selection; transform several cels over a range | A1 | E05, E06, C01 |
| [P27](docs/migration/tasks/P27.md) | Upstream: skew, brush flip and rotate, 8-connected fill, fill and stroke selection, rounded rectangles, Paste Special | A1 | E03, E06, E13, E15 |
| [P28](docs/migration/tasks/P28.md) | Upstream: Export As dialog | A3 | P04, P06, U09 |
| [P29](docs/migration/tasks/P29.md) | Upstream: sprite sheet extras and import options | A2 | P03, P04, A04 |
| [P30](docs/migration/tasks/P30.md) | Upstream: remaining CLI flags and SVG save | A2 | P29, A05 |
| [P31](docs/migration/tasks/P31.md) | Upstream: non-adjacent timeline selection | A1 | C01, E08 |
| [P32](docs/migration/tasks/P32.md) | Upstream: timeline thumbnails, first frame number, tag dragging, play subtags, file drop | A3 | P04, P31, U03 |
| [P33](docs/migration/tasks/P33.md) | Upstream: wheel and drag-value bindings, context-aware keys, extra mouse buttons | A3 | U08 |
| [P34](docs/migration/tasks/P34.md) | Upstream: extension packages | A3 | P23, P35, U08 |
| [P35](docs/migration/tasks/P35.md) | Upstream: scripting API direction and first object-model slice | A2 | P03, P04, A07 |
| [P36](docs/migration/tasks/P36.md) | Upstream: docking workspace, saved layouts, Run Command window | A3 | U01 |
| [P37](docs/migration/tasks/P37.md) | Upstream: data recovery extras | A2 | F11 |

The architecture gates run in this order.

| HANDOFF step | Gate |
| --- | --- |
| 1. Shared edit path | F01 → F02 → F12 |
| 2. Tiled pixels and undo | F03 after the shared edit path |
| 3. Rendering and performance | F09 after F03 and F08. Finish CI and license resolution (F06, F07) during steps 1–3. |
| 4. Model and format registry | F04 after the phase 3 checks, then F05 |
| 5. Recovery and new frontends | F11 after F05, then U10 and U11 once U01 is ready |

## 8. Task scopes and layout

Each task record describes its candidate write paths and acceptance checks. Coordinate overlaps through the shared lock and peer requests. Bare `tools/` and `commands/` paths are relative to `crates/pixelee-editor/src/`.

Planned layout:

- `crates/pixelee-editor/src/` holds `session.rs`, `tool.rs`, `tools/{brush,ink,shapes,fill,select,move_tool,symmetry,picker}.rs`, `commands/{layer,frame,sprite,color_mode,palette,clipboard,text,brush}.rs`, and `filters/*.rs`.
- `crates/pixelee-ui/src/` holds `app.rs`, `canvas.rs`, `commands.rs`, `toolbox.rs`, `timeline.rs`, `layers.rs`, `color.rs`, `view.rs`, `prefs.rs`, `files.rs`, and `dialogs/*.rs`.
- `crates/pixelee-studio` becomes the CLI and the desktop launcher only.
- New crates for imported features: `pixelee-model3d` (Six Surface and Model Studio), `pixelee-versions` and `pixelee-recorder`. A3 adds each crate to the workspace manifest when its first task starts.

### Import rules

Current Aseprite is proprietary under its EULA. This project is GPL-2.0-only. These rules keep the import legal.

- **Your own features (S, M, O, C, V, R and H tasks).** Work from [import-own.md](docs/migration/import-own.md). You may read your own commits in `C:\Users\leero\Source\Repos\aseprite2` since merge-base `9cf3c128f` and your docs in its `docs/aseprite2/`. Do not read or translate the surrounding upstream Aseprite code. Rewrite tests from the described behaviour rather than translating the C++ test files, because those files carry the Aseprite EULA header.
- **Upstream Aseprite features (P tasks).** This is a clean-room implementation. Work only from [import-upstream.md](docs/migration/import-upstream.md), Aseprite's public documentation, release notes, scripting API reference and the public ASE file specification, and from observing the running application. Never open Aseprite source code, in aseprite2 or on GitHub. Do not copy Aseprite's bundled themes, palettes, key files or other assets. Generate fixtures with our own writer.
- **LibreSprite C++.** It is GPL-2.0 and may be read and ported freely, as before.
- **Dependencies.** Follow [RULES.md licensing](RULES.md#7-licensing). The inventories flag `notify`, `blake3` and `xxhash-rust` as not allowed.
- **Open decisions.** When an inventory lists an open question for your task, record the answer and who gave it in the task record before implementing. Ask the user when it changes behaviour they will see.

## 9. Checks

Run focused regressions for each behavior change and the applicable integrated checks below. For a worktree exception, record results before merging and rerun them on the shared checkout after removal. A documentation or inventory task records the checks relevant to its deliverable.

```sh
export CARGO_TARGET_DIR=target/shared CARGO_INCREMENTAL=0
cargo fmt --all --check
cargo clippy --locked --workspace --all-features --all-targets -- -D warnings
cargo test --locked --workspace --all-features
cargo run --locked -p pixelee-studio --example document_smoke
cargo check --locked -p pixelee-studio --lib --target wasm32-unknown-unknown
```

In PowerShell, set `$env:CARGO_TARGET_DIR = 'target/shared'` and `$env:CARGO_INCREMENTAL = '0'`. Every agent builds into the one shared directory, so the dependencies are compiled and stored once. Do not make a directory of your own, for a worktree, a mutation run or a release build. Cargo locks the directory while it builds, so a second agent waits for the first instead of corrupting it. Incremental caches are off because they roughly double the size and give little to full check runs. Each worktree path builds its own copy of the workspace crates, so reuse one worktree path per agent (such as `../pixelee-wt-a1`) rather than one per task. Delete an old per-agent directory under `target/` once your work no longer needs it. The toolchain version comes from `rust-toolchain.toml`. Add the checks your task names, such as fixture comparisons, benchmarks, or target builds. Record exact commands or manual steps, revision, platform, profile where applicable, and results in the `DONE` entry and task record. Check results against the revision that will ship. A run amid concurrent input changes is provisional. WASI, browser compilation, browser runtime, Android compilation, emulator, physical device, and each native runtime have distinct evidence. Reuse the existing [Rust workflow](.github/workflows/pixelee-rust.yml) and [handoff commands](HANDOFF.md#verification-and-continuation).

## 10. Definition of done

- Meet the task’s acceptance checks and attach the appropriate regression, compatibility and runtime results. Update [HANDOFF.md](HANDOFF.md) in the same change when status, a known gap, or verified evidence changes.
- Run `graphify update .` after code changes, as described in [tools and code discovery](#tools-and-code-discovery). Follow [RULES.md](RULES.md) and preserve existing behavior until its replacement passes.
- Each option and branch of the delivered behaviour has a passing test named in the [coverage matrix](docs/migration/coverage/). A4 verifies the task after it is marked `Done`.
- Mark `Done` in the task record after verification and append a `DONE-<GUID>` entry with the integrated revision, commands or steps and results. Release the task's active write paths.
