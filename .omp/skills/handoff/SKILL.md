---
name: handoff
description: Write or continue the one-per-ticket handoff that makes every agent turn resumable.
disable-model-invocation: true
---

# Handoff

The canonical writer of the handoff file. `CLAUDE.md` sets the contract; this skill is the exact procedure and the full stage-boundary format. The main agent keeps the file current before every reply: it rewrites the compact turn handoff when state changed, and always writes the full 40-line handoff at a stage boundary, even when the next phase continues in the same context. The file is what a fresh session reads.

Until the branch names a ticket, the file is `$TMPDIR/<repo>-handoff.md`, `<repo>` the repository directory name. Once it does, the file is `$TMPDIR/<ticket>-handoff.md` (`/tmp` when `TMPDIR` is unset), `<ticket>` the `<PREFIX>-<n>` in the branch name, and the repo file is deleted. One file per ticket (one per repo before the ticket), rewritten on a state-changing turn and at every boundary — never one per step.

## Turn handoff

- **Format** — the compact fields in `CLAUDE.md` → **Context and handoffs** item 3, at most 12 lines and about 150 tokens. Derive the ticket, branch, files, and suggested skills; record only phase and active todo, `HEAD`, what landed, next step and seam, one next command, failing test or repro, new risks, and invariants only if changed.
- **Trigger** — the turn changed files, `HEAD`, the active todo, the next step, the failing test, or a risk. A pure question or read that changes none of these leaves the file as-is and still current; say so instead of rewriting.
- **Cost** — build it from state already in context. Do not re-read the handoff, ticket, plan, or diff to write it; do not paste it into the reply; never append a history.
- **Message** — one line: the handoff is current at the path, so the user can continue here or start a fresh session from it.

## Stage handoff

At a stage boundary, write the full format, at most 40 lines, in order:

- **Phase** — the phase that just finished and the one that starts; mirror the active todo.
- **Ticket** — the tracker ticket URL, or `none` before the ticket exists.
- **Branch** — `git rev-parse --abbrev-ref HEAD`.
- **HEAD** — `git rev-parse HEAD`; the next phase compares this.
- **What landed** — one line per behavior, not per file.
- **Next step** — the first unticked plan item and its seam; the full plan stays on the ticket.
- **Next command** — one executable command the fresh session runs first, or `none`.
- **Failing test or repro** — the command and its current result, or `none`.
- **Files touched** — the paths the next phase will see in `git diff`.
- **Open risks** — what may break, and why it is not yet fixed.
- **Invariants** — the repo rules this phase must keep (subject scope, soft deletes, no `console.log`).
- **Suggested skills** — `tdd` for Build, `code-review-and-quality` for Verify, `handoff` for Reset.

Reference plans, ADRs, and issues by path or URL. Never restate them. Redact secrets, tokens, and personal data.

## Subagents

A delegated agent never writes the ticket or repo file; parallel slices would clobber it. Its final message ends with a `## Handoff` block on the compact fields, at most 12 lines; the parent folds it in before its next reply. When the subagent reports no work, nothing is merged.

## Start

The next phase does this before anything else:

- Read the branch. A branch that names `<PREFIX>-<n>` makes `<ticket>` that id.
- Read the handoff before anything else: `$TMPDIR/<ticket>-handoff.md` when the branch names a ticket, otherwise `$TMPDIR/<repo>-handoff.md`. Absent: start immediately, do not write a summary.
- Print the active todo stage, then compare the handoff's **HEAD** with `git rev-parse HEAD`. Equal means run **Next command**; read nothing beyond what it names. Different means the handoff is stale: read `git diff --stat <handoff-head>..HEAD` and only the files it names that change the next command.
- Never read the previous transcript, the full plan, or the whole ticket to reconstruct context. The handoff plus the next command is the whole context.

## Finish

At a stage boundary, overwrite the same file with the full **Stage handoff** after the phase's checks pass. Never commit it: it lives in the temp directory, not the repo. Say the handoff is current and that the next phase starts in a fresh session from that file; when the host cannot start one, say so and continue here. When a PR is open and green, write **Next command** as `gh pr checks <n>`, record the review verdict, and stop for the user's explicit merge approval. The push, create, and merge gates are `CLAUDE.md` → **Pull requests**; do not put a gated command in the handoff until the user approves it.
