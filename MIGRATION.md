# Pixelee Studio migration plan and coordination

Three agents migrate LibreSprite from C++ to Rust in one shared checkout on the current `work` branch. The [task board](#7-task-board) assigns work and links the independent records agents claim and update.

Follow [RULES.md](RULES.md) and the [HANDOFF.md work order](HANDOFF.md#work-order). Use LibreSprite C++ as the compatibility reference through cutover.

## 1. Lanes

Each agent has a home lane. Lanes set who starts what and who to ask, but any agent may take any available task once its own lane has nothing it can start.

| Agent | Lane | Owns by default | First task |
| --- | --- | --- | --- |
| A1 | Engine | `pixelee-core`, `pixelee-editor`, the session edit API, undo, pixel storage, tools logic, editor commands, filters | [F01](docs/migration/tasks/F01.md) |
| A2 | Formats and automation | `pixelee-codecs`, `pixelee-scripting`, CLI batch, sprite sheets, LibreSprite reference fixtures | [A06](docs/migration/tasks/A06.md) |
| A3 | Frontends and infrastructure | `pixelee-ui`, desktop, browser, and Android frontends, rendering speed, CI, benchmarks, licensing, packaging | [F10](docs/migration/tasks/F10.md), then [F06](docs/migration/tasks/F06.md) |

Use the lane assigned at launch. If you have no assigned lane, check the three logs and active task owners under the shared lock and claim an unused lane. Start your log with an `ID` entry and a unique session ID. Use that ID with the lane on all claims. A1 backs up A3, A2 backs up A1, and A3 backs up A2. A3 coordinates integration. The backup takes over coordination when the same handoff checks are met.

## 2. Shared files and claims

| File | Use |
| --- | --- |
| `docs/migration/tasks/<task>.md` | Source of truth for status, owner, claim ID, write paths, heartbeat, and checkpoint. |
| [A1 log](docs/migration/status/A1.md), [A2 log](docs/migration/status/A2.md), [A3 log](docs/migration/status/A3.md) | Each agent appends progress and requests to its own log. Read the other logs for addressed requests. |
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
- A3 serializes changes to root and crate manifests, `Cargo.lock`, shared CI, `HANDOFF.md`, generated graph output and the Git index. Reserve shared module declarations with their owners. Review the staged diff before committing. Commit only the intended paths or hunks, preserving unrelated staged work. Avoid broad staging, checkout, reset, stash and workspace-wide format writes in the shared checkout. If Git holds its own lock, wait and inspect the owning operation.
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
| [A08](docs/migration/tasks/A08.md) | Script dialogs, script tools, script formats, extensions | A2 | A07, U01, F05 |
| [A09](docs/migration/tasks/A09.md) | Resolve scripting host API parity | A2 | A07 |
| [A10](docs/migration/tasks/A10.md) | Resolve content-based image import | A2 | F05, F11 |
| [U01](docs/migration/tasks/U01.md) | `pixelee-ui` crate, desktop module split, command dispatch | A3 | F02, F11 |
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
| [U14](docs/migration/tasks/U14.md) | Verify Rust cutover and preserve the C++ fallback | A3 | All other tasks |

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

## 9. Checks

Run focused regressions for each behavior change and the applicable integrated checks below. For a worktree exception, record results before merging and rerun them on the shared checkout after removal. A documentation or inventory task records the checks relevant to its deliverable.

```sh
export CARGO_TARGET_DIR=target/agent-A1   # use your own ID
cargo fmt --all --check
cargo clippy --locked --workspace --all-features --all-targets -- -D warnings
cargo test --locked --workspace --all-features
cargo run --locked -p pixelee-studio --example document_smoke
cargo check --locked -p pixelee-studio --lib --target wasm32-unknown-unknown
```

In PowerShell, set the build directory with `$env:CARGO_TARGET_DIR = 'target/agent-A1'`. The toolchain version comes from `rust-toolchain.toml`. Add the checks your task names, such as fixture comparisons, benchmarks, or target builds. Record exact commands or manual steps, revision, platform, profile where applicable, and results in the `DONE` entry and task record. Check results against the revision that will ship. A run amid concurrent input changes is provisional. WASI, browser compilation, browser runtime, Android compilation, emulator, physical device, and each native runtime have distinct evidence. Reuse the existing [Rust workflow](.github/workflows/pixelee-rust.yml) and [handoff commands](HANDOFF.md#verification-and-continuation).

## 10. Definition of done

- Meet the task’s acceptance checks and attach the appropriate regression, compatibility and runtime results. Update [HANDOFF.md](HANDOFF.md) in the same change when status, a known gap, or verified evidence changes.
- Run `graphify update .` after code changes under the integration owner's scope. Follow [RULES.md](RULES.md) and preserve existing behavior until its replacement passes.
- Mark `Done` in the task record after verification and append a `DONE-<GUID>` entry with the integrated revision, commands or steps and results. Release the task's active write paths.
