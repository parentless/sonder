# Agent Instructions

This project uses **bd** (beads) for issue tracking. Run `bd prime` for full workflow context.

## Build & Test

CI runs all five; run them before committing:

```bash
cargo build
cargo fmt --all --check
cargo clippy --all-targets
cargo test
cargo test --test ui_rendering
```

### Visual regression checks

`cargo test --test ui_rendering` renders whole windows and compares them pixel by
pixel against `tests/visual/baseline`. Any change to a view's layout or pixels
fails it by design, including changes that only alter an element's size.

The baseline is captured on the CI platform, currently macOS 15. Native
rasterization varies between macOS versions, so running it on a newer machine
reports differences that are not regressions. Judge a change by *where* the
pixels differ rather than by the pass or fail: an unintended layout shift moves
controls that the change should not have touched.

To accept an intended visual change, capture on the CI platform rather than
locally. Push the branch, then run `scripts/accept-baseline.sh`: it dispatches
**Regenerate screenshots**, waits, copies only the changed images over
`tests/visual/baseline/*.png`, refreshes `manifest.json` provenance and lists what
changed. Review those images, edit `reviewed_changes`, then commit. (Pass a run id
to accept an existing run.)

`scripts/ship.sh` pushes the branch and waits for CI, printing one summary line;
`scripts/ship.sh --main` fast-forwards `main` and also waits for the release. Prefer
them to polling `gh` by hand. `tests/visual/README.md` has the detail.

## Releases

Every push to `main` runs `.github/workflows/release.yml`, builds and tests the Windows client, and uploads optimized executable/checksum artifacts. If `windows.yml` was already run by hand on the same commit and passed, it publishes that build instead, in about a minute. A new stable Cargo package version publishes a matching `vMAJOR.MINOR.PATCH` GitHub release. Published versions are immutable; later pushes with the same version keep their artifacts in the workflow run. A matching `v*` tag can also trigger publication.

Do not create the GitHub release manually. The workflow uploads assets to a draft and publishes it only after uploads finish, so installed copies never see incomplete releases. Bump both Cargo.toml and Cargo.lock before releasing an update. Keep versions plain `MAJOR.MINOR.PATCH`.

Windows builds embed their own GitHub repository as the update feed. Downloads and checksum validation run in the background; installation is initiated in Settings. See `docs/RELEASING.md` for publication and update details. macOS source support remains, but this fork's release workflow does not publish signed DMGs or Sparkle appcasts.

## Non-Interactive Shell Commands

**ALWAYS use non-interactive flags** with file operations to avoid hanging on confirmation prompts.

Shell commands like `cp`, `mv`, and `rm` may be aliased to include `-i` (interactive) mode on some systems, causing the agent to hang indefinitely waiting for y/n input.

**Use these forms instead:**
```bash
# Force overwrite without prompting
cp -f source dest           # NOT: cp source dest
mv -f source dest           # NOT: mv source dest
rm -f file                  # NOT: rm file

# For recursive operations
rm -rf directory            # NOT: rm -r directory
cp -rf source dest          # NOT: cp -r source dest
```

**Other commands that may prompt:**
- `scp` - use `-o BatchMode=yes` for non-interactive
- `ssh` - use `-o BatchMode=yes` to fail instead of prompting
- `apt-get` - use `-y` flag
- `brew` - use `HOMEBREW_NO_AUTO_UPDATE=1` env var

<!-- BEGIN BEADS INTEGRATION v:1 profile:minimal hash:970c3bf2 -->
## Beads Issue Tracker

This project uses **bd (beads)** for issue tracking. Run `bd prime` to see full workflow context and commands.

### Quick Reference

```bash
bd ready              # Find available work
bd show <id>          # View issue details
bd update <id> --claim  # Claim work
bd close <id>         # Complete work
```

### Rules

- Use `bd` for ALL task tracking — do NOT use TodoWrite, TaskCreate, or markdown TODO lists
- Run `bd prime` for detailed command reference and session close protocol
- Use `bd remember` for persistent knowledge — do NOT use MEMORY.md files

**Architecture in one line:** issues live in a local Dolt DB; sync uses `refs/dolt/data` on your git remote; `.beads/issues.jsonl` is a passive export. See https://github.com/gastownhall/beads/blob/main/docs/SYNC_CONCEPTS.md for details and anti-patterns.

## Agent Context Profiles

The managed Beads block is task-tracking guidance, not permission to override repository, user, or orchestrator instructions.

- **Conservative (default)**: Use `bd` for task tracking. Do not run git commits, git pushes, or Dolt remote sync unless explicitly asked. At handoff, report changed files, validation, and suggested next commands.
- **Minimal**: Keep tool instruction files as pointers to `bd prime`; use the same conservative git policy unless active instructions say otherwise.
- **Team-maintainer**: Only when the repository explicitly opts in, agents may close beads, run quality gates, commit, and push as part of session close. A current "do not commit" or "do not push" instruction still wins.

## Session Completion

This protocol applies when ending a Beads implementation workflow. It is subordinate to explicit user, repository, and orchestrator instructions.

1. **File issues for remaining work** - Create beads for anything that needs follow-up
2. **Run quality gates** (if code changed) - Tests, linters, builds
3. **Update issue status** - Close finished work, update in-progress items
4. **Handle git/sync by active profile**:
   ```bash
   # Conservative/minimal/default: report status and proposed commands; wait for approval.
   git status

   # Team-maintainer opt-in only, unless current instructions forbid it:
   git pull --rebase
   bd dolt push
   git push
   git status
   ```
5. **Hand off** - Summarize changes, validation, issue status, and any blocked sync/commit/push step

**Critical rules:**
- Explicit user or orchestrator instructions override this Beads block.
- Do not commit or push without clear authority from the active profile or the current user request.
- If a required sync or push is blocked, stop and report the exact command and error.
<!-- END BEADS INTEGRATION -->

<!-- BEGIN BEADS CODEX SETUP: generated by bd setup codex -->
## Beads Issue Tracker

Use Beads (`bd`) for durable task tracking in repositories that include it. Use the `beads` skill at `.agents/skills/beads/SKILL.md` (project install) or `~/.agents/skills/beads/SKILL.md` (global install) for Beads workflow guidance, then use the `bd` CLI for issue operations.

### Quick Reference

```bash
bd ready                # Find available work
bd show <id>            # View issue details
bd update <id> --claim  # Claim work
bd close <id>           # Complete work
bd prime                # Refresh Beads context
```

### Rules

- Use `bd` for all task tracking; do not create markdown TODO lists.
- Run `bd prime` when Beads context is missing or stale. Codex 0.129.0+ can load Beads context automatically through native hooks; use `/hooks` to inspect or toggle them.
- Keep persistent project memory in Beads via `bd remember`; do not create ad hoc memory files.

**Architecture in one line:** issues live in a local Dolt DB; sync uses `refs/dolt/data` on your git remote; `.beads/issues.jsonl` is a passive export. See https://github.com/gastownhall/beads/blob/main/docs/SYNC_CONCEPTS.md for details and anti-patterns.
<!-- END BEADS CODEX SETUP -->
