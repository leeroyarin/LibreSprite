# Instructions for Pixelee Studio

## Code Standards

- Keep code comments concise and avoid redundant commentary.
- Use simple, clear wording in comments.
- Reuse existing infrastructure where practical and preserve existing behavior during the Rust migration.
- Read relevant files and understand existing patterns before changing code.
- Do not split prose mid-sentence to fit a fixed line length.
- Reuse test infrastructure and add meaningful checks for changed behavior.
- Use `Assisted-by: Codex` in commits with substantial agent assistance.

## Architecture rules

- Read [RULES.md](RULES.md) before changing anything under `crates/`, and follow it in every task.
- Read [HANDOFF.md](HANDOFF.md) for the current status, the known rule violations, and the agreed work order. Follow that order unless the user asks otherwise.
- Do not extend code listed as a known violation. Move it toward the rule first, or record in HANDOFF.md why that was not possible.
- If a request conflicts with RULES.md, tell the user before implementing it.
- Update HANDOFF.md in the same change whenever a status, a known gap, or a verification result changes.

## Multi-agent migration

- Four agents share this checkout: A1, A2 and A3 implement, and A4 tests and verifies. Before any migration work, read [MIGRATION.md](MIGRATION.md) and follow its protocol for identity, claiming tasks, heartbeats, requests, takeover, worktrees, and carryover.
- Take work only from the task board in MIGRATION.md, and change only the paths of the task you hold.
- Find code with graphify as described in MIGRATION.md under "Tools and code discovery", for both the C++ reference and the Rust crates. Run `graphify update .` after code changes.
- Write status reports only to your own log in `docs/migration/status/`, and read the other agents' logs at every heartbeat.

## graphify

This project has a knowledge graph at graphify-out/ with god nodes, community structure, and cross-file relationships.

When the user types `/graphify`, use the installed graphify skill or instructions before doing anything else.

Rules:
- When graphify-out/graph.json exists, run `graphify query "<question>"` before your first grep, search or source-file read for a codebase question, and put this rule in every subagent prompt that explores code. Read raw files only for lines the graph or an earlier read already located. Use `graphify path "<A>" "<B>"` for relationships and `graphify explain "<concept>"` for focused concepts. When the answer is under a Markdown heading, `graphify section "<heading>"` prints that section's text, so the .md need not be opened. These return a scoped subgraph, usually much smaller than GRAPH_REPORT.md or raw grep output.
- Dirty graphify-out/ files are expected after hooks or incremental updates; dirty graph files are not a reason to skip graphify. Only skip graphify if the task is about stale or incorrect graph output, or the user explicitly says not to use it.
- If graphify-out/wiki/index.md exists, use it for broad navigation instead of raw source browsing.
- Read graphify-out/GRAPH_REPORT.md only for broad architecture review or when query/path/explain do not surface enough context.
- After modifying code, run `graphify update .` to keep the graph current (AST-only, no API cost).
- A committed graphify-out/graph.json is rewritten whole on every build, so a large diff to it in a pull request is expected. Do not flag it as churn or suggest skipping the graph rebuild or its hooks.
