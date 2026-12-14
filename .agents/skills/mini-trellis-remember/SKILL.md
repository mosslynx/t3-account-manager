---
name: mini-trellis-remember
description: "Save confirmed decisions, rejected approaches worth not retrying, and reusable findings. Update an existing README, docs page, or spec instead of copying it, and add a dated entry only for explicit requests or useful handoffs and milestones. Use when asked to remember, to update the project description from current code, when a decision is confirmed, for a useful session/compact handoff, or to save knowledge from selected history via session-insight."
---

# Remember

Save confirmed decisions and findings that will inform a future project decision. A project correction or confirmation authorizes saving it unless the user opts out. For explicit contract maintenance use `mini-trellis-update-spec` once. A rejected approach can also be worth preserving with the reason it was rejected. A question, ordinary edit or session ending alone requires no note.

For ordinary work status, update the existing plan or report and finish. For a journal-only request, go directly to the dated entry below. For selected sessions or supplied text exports, reuse the sources and corrections identified through `mini-trellis-session-insight`.

## Update one owner

Read the existing document first. Do not copy the same description into a second file. Use `mini-trellis mem docs "<topic>"` and `mem read` only for missing facts. Preserve conditions, exceptions, negations and uncertainty. Record agreed future work as agreed. Keep the language of the original and use the requested or discussion language for new notes. Reuse returned contents while unchanged. Verify the saved section once and finish authorized updates without asking again between writes.

## Research and project descriptions

When a note's lifecycle matters, keep its optional top-level `status` accurate. Use `proposed` for discussion, `planned` for an accepted future decision, `implemented` for a verified change and `active` for a current rule. Use `superseded` with a project-relative `superseded_by` for a replacement or `deprecated` when a rule is retired. Never promote an unconfirmed proposal to a project rule.

Start a research topic only when you can name the reader's future decision, cite the evidence and find no existing home. The first useful finding can qualify. Compare the subject and conditions with nearby topics. Put current conclusions first, then reasons, source links and open questions. Include the project's Chinese terms and English identifiers together when both are used. Keep one-off runs in the task materials. Keep the rationale here when a rule moves into spec.

For a request to update the project description, cover the project's purpose, implemented capabilities, main modules and constraints in the existing description. If a requested check finds nothing new, leave the topic and journal as they are.

## Dated entries

A verified topic completes a normal remember request, including on installations whose older stock guide required a journal. Record a journal only on explicit request or for an event or handoff worth finding by date. For the same occurrence and outcome, link to the original entry as written. Record a distinct occurrence, a changed outcome worth dating or an explicitly requested separate entry, even under the same title. Edit an old entry only when asked to correct it.

Use the installed recorder with a verified `--topic` path. It accepts project-root README*.md, spec or research .md, and .md or .mdx under root docs/ or doc/. For a standalone handoff omit `--topic`. Package READMEs and task plans are outside this set. If a text reference is enough, put its actual path in `--summary` instead. Report a required structured link as pending when unsupported.

```bash
python ./.trellis/scripts/add_session.py \
  --title "Short title" \
  --commit - \
  --summary "What happened, what was decided, what to reuse" \
  --topic .trellis/research/example.md
```

`--commit` defaults to `-` (no Git evidence). Use `--no-commit` if commits are forbidden and whenever organizing selected history, including with legacy auto-commit enabled. After recording, check the entry, any topic link and its index row. If validation rejects a path, correct the input before recording. Never repeat an unsupported argument. If the journal was saved but its index failed, repair the reported issue and rerun the same valid request to finish the index. Keep the verified topic. When tidying older records, preserve any decision or correction for which a journal is the only source.

For a memory-only request reply with one short sentence linking the actual topic and any journal entry written. Report conflicts and partial writes. A journal entry alone does not update a topic.
