<!-- TRELLIS:START -->
# mini-trellis

This project uses mini-trellis as a memory layer. Working knowledge lives under `.trellis/`:

- `.trellis/spec/` — durable contracts (short markdown; read `index.md` first)
- `.trellis/research/` — topic inbox (`<topic>.md`; `README.md` is not a topic)
- `.trellis/workspace/` — per-developer journals

Record a session with `/mini-trellis:remember` (Claude/OpenCode), `/mini-trellis-remember` (Pi/OMP/Kiro/Antigravity), `$mini-trellis-remember` (Codex/ZCode), or the `mini-trellis-remember` skill (Cursor and DeepSeek Harness). Read current referenced files first. For missing project facts, use `mini-trellis mem docs "<topic>" --path "<current path>"`; expand evidence with `mini-trellis mem read "<ref>"`. Use `mini-trellis mem search` only for missing dialogue evidence. Compaction alone requires no search, skill reload, or new memory record. Promote lasting boundaries into spec with `mini-trellis-update-spec`.

When the user confirms or corrects a project rule, save it through remember even without an explicit “remember” request, unless they ask not to save. An agreed future policy is recorded as agreed, not implemented. Record reusable findings only when they are confirmed and useful beyond the current turn. Questions, reviews, ordinary edits and unconfirmed proposals need no new record. New installs write notes without an automatic git commit; use `mini-trellis doctor` to check host wiring and `mini-trellis refresh --dry-run` before refreshing assets.

Keep one current rule in the document that already owns it. Preserve conditions with their rules: “when X, do not Y” must not become “never Y.” Unconfirmed scope, exceptions, and implementation choices stay open or are labeled as inference, not added to the contract.

For a confirmed update, use remember to edit the existing topic, verify the saved section once, and stop there unless a journal was requested or a milestone or handoff is worth finding by date. For a dated entry check its link and index row. Complete these authorized steps in the same turn without asking again between writes. Reuse returned file contents while unchanged instead of repeating reads. Journal-only success is not topic success; report partial writes accurately. New notes follow the requested or discussion language; updates preserve the document language.

For a memory-only update, reply with one short sentence using actual Markdown links to the topic and any recorded journal; expand for conflicts or partial writes. In a development task, include the links briefly with the requested result. Update affected README/docs/spec/research descriptions, including stale implementation status, in the same turn as the code. This maintenance needs no separate remember request or new journal entry.

When recall excerpts already answer the question with source and qualifiers, cite them and stop. Expand only missing context; do not repeat a lookup or fall back to dialogue-only `search` merely to reconfirm sufficient evidence.

Use project knowledge or supply Markdown/text exports when working with earlier ZCode, Kiro, or OMP conversations. To organize selected past sessions or supplied exports into project knowledge, use `mini-trellis-session-insight`, update existing documents, and preserve sources.

For work that needs several ordered file changes and follow-up, use `mini-trellis-plan` and `mini-trellis-task` with `mini-trellis task` to keep one current task record under `.trellis/tasks/`. Do not create task records for ordinary discussion, read-only checks, or small changes. Record the task goal, allowed scope, reference paths, completion conditions, steps, and actual check results. A step is complete only after its check passes. Keep implementation permission separate from task progress. Creation defaults to inspection only; `--implement` or `task permission <id> implement` records permission already given by the user. Record updates do not authorize code changes.

When a new idea is still under discussion, do not change task requirements or business documents; `task step-pause` may record affected work as paused. Pause only affected work, continue unrelated work, and mark the idea as not adopted in the conversation summary. When the user clearly adopts a new direction, update the business document and affected active documents, then use `task adopt --base <revision>` with the revision and proposal Markdown from `task snapshot <id>` and affected step numbers; it preserves the previous task in History and resets affected checks. Archived documents stay unchanged. If adoption does not include permission to implement, update the records and stop before code changes. Preserve existing code until the adopted direction is authorized for implementation.

Use `mini-trellis task find` for read-only discovery and `mini-trellis task context` to restore only the selected task's current state. Read referenced files only where the current step needs them. Keep project-file lookup separate from conversation-history lookup. If no task is selected or task state is ambiguous, ask the user which task to continue; do not guess from names, timestamps, or old conversation content. Completed tasks remain in `.trellis/tasks/` and are not automatically restored.

For a project overview use `mini-trellis status`. Planning alone stays read-only. For “continue”, use the selected task and current tool list. For “where are we?”, report progress without changing it. For “is it done?”, check the deliverable against every completion condition. Use `mini-trellis mem check` for a knowledge review and verify possible conflicts before changing any rule.

Managed by mini-trellis. Edits outside this block are preserved.
<!-- TRELLIS:END -->
