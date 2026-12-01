---
description: Run one Qordia milestone from docs/BUILD_PLAN.md (usage: /milestone M0)
argument-hint: M0 to M8
---

Read CLAUDE.md, docs/ENGINEERING_STANDARDS.md and docs/BUILD_PLAN.md.

Work on milestone **$ARGUMENTS** only. Follow the "Prompt" block of that milestone in docs/BUILD_PLAN.md exactly, including any design step where you must stop and wait for my OK before writing code.

When the work is done:
1. Run every acceptance check for $ARGUMENTS and `cargo xtask check` (once it exists), and report pass or fail with evidence.
2. Tick the checkboxes for $ARGUMENTS in docs/BUILD_PLAN.md that passed.
3. Summarise what changed, and list anything I must do myself (accounts, certificates, secrets).
