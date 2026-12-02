# Qordia: start here

This folder is the seed for the Qordia repository. It contains the instructions Claude Code needs; there is no code yet. Claude Code writes the code milestone by milestone.

## What you need installed
- Git, Node.js 22 or newer, pnpm (`npm i -g pnpm`)
- Rust stable (https://rustup.rs) and the Tauri 2 prerequisites for your OS (https://tauri.app/start/prerequisites/)
- Claude Code (`npm i -g @anthropic-ai/claude-code`)

## Steps
1. Unzip into an empty directory and open a terminal there.
2. `git init && git add . && git commit -m "Seed Qordia plan"`
3. Run `claude`.
4. Type `/milestone M0`. Claude will propose the file tree, crate graph and CI, and wait for your OK.
5. Approve, let it build, review, commit. Then `/milestone M1`, and so on up to M8.
6. Use `/check` at any time to run all quality gates and audit against the engineering standards.

## What is in here
- `CLAUDE.md`: project rules Claude Code reads every session (architecture, crates, commands).
- `docs/ENGINEERING_STANDARDS.md`: NASA Power of 10 rules for Rust, architecture patterns, no-duplication rules.
- `docs/BUILD_PLAN.md`: milestones M0 to M8 with tasks, acceptance checks and prompts.
- `.claude/commands/`: `/milestone` and `/check` slash commands.
- `docs/adr/`: where architecture decisions go.

Tip: start each milestone in a fresh session (`/clear`), and push to GitHub after M0 so CI runs on Windows and macOS.
