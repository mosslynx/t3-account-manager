---
name: mini-trellis-plan
description: "Plan multi-step changes, clarify scope and define verifiable outcomes. Use for 先规划一下, 先不要实施, 制定计划, 拆解任务 or a request for a plan before editing."
---

# Plan a change

Read the latest request, its constraints and referenced files. Inspect the current implementation, tests and owning documents. Use `mini-trellis mem docs "<goal>"` for missing project facts and search dialogue only for missing decisions. Discussion and research alone stay read-only.

1. Check an explicit original first. Otherwise run `mini-trellis task find` and follow `--offset` until neither directory has a next page. A goal filter matches titles, paths and v1 goals. Open plausible originals to compare scope and completion conditions. Report unreadable items and ambiguous matches. Reuse the same original for the same goal.
2. State the observed gap, allowed changes, constraints, dependencies and how a user will verify the outcome. Ask only about decisions that change the result or authorization. While waiting, plan only common, independent work. A plan request alone grants no implementation permission.
3. For an authorized new multi-step plan run `mini-trellis task create --title "<title>" --goal "<outcome>" --scope "<boundary>" --reference <path> --done "<observable condition>" --step "<action>" --check "<entry point and expected result>"`. Repeat paired steps and checks in order. Add `--implement` only for existing implementation authorization. Verify with `task show <id>`. Keep a single v1 Markdown record in `.trellis/tasks/`.
4. For actual prerequisites use `--depends 3=1,2` on creation. Only earlier steps are allowed. For a specific deliverable or input whose contents determine a check, add `--watch 2=src/example.ts`. Use only known project files. A reference alone does not imply a dependency.
5. Existing ordinary Markdown plans remain in place. Use `task context <path>` and read the original. Edit only when requested, preserving its format. Keep evidence files as references. For changes to a managed plan use the adoption process in `mini-trellis-task`.

For example, verify that replaying the same notification twice yields one ledger entry. A code change alone cannot prove that outcome.
