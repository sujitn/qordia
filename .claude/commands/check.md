---
description: Run all Qordia quality gates and report results
---

Run the full quality gates: `cargo xtask check`, `pnpm lint` and `pnpm test` (skip any that do not exist yet and say so). Report each result with the failing output. Then check the latest changes against docs/ENGINEERING_STANDARDS.md (Power of 10 rules, dependency direction, duplication), and review them for unused code, correctness, AI slop and over-engineering. List every finding with file and line. Do not fix anything unless I ask.
