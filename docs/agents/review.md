# Review and merge policy

`skill://code-review-and-quality` is the independent pass over a diff. CI is the
mandatory reviewer: a change merges only after the checks are green. A review
that finds no issues does not replace the checks, and a green check does not
replace the review.

## Review scope

Start with `git diff --stat`; read only changed files and the ranges those files
need. Do not read the whole repository, re-read a file already in context, or
re-run a check to confirm a finding. One pass, one verdict.

## Risk lane

A human gives the second pair of eyes when a change is hard to reverse: database
migrations and schema, auth and permissions, payments and webhooks, deploy and
key handling, and public contracts (APIs, events, file formats). Everything else
may merge after the checks are green and the review findings are closed.

## Maintenance lane

A change confined to docs, checks, CI, version pins, ignore rules, or release
housekeeping may land directly on the base branch with no ticket or pull request.
It still needs the full checks green and a `git diff` self-review. Shipped
skills, the installer, adapters, the lock format, and the cycle's stages and
gates stay on the five-stage path. On GitHub the base branch is protected:
pull requests require the CI checks, and repository admins may bypass the
ruleset for this lane.

## Full gate

Run it with one line (drop the last `&& anchor test` until the program is
deployed):

```bash
cargo fmt --check && cargo clippy --workspace -- -D warnings && cargo test --workspace && bun run --cwd apps/web build && anchor test --skip-build --skip-deploy
```

A task branch is ready to open a pull request only when every item holds:

- every ticket `## Plan` step is ticked and `## Verify` passes;
- `bun run gate` is green (and `gate:full` once the program is deployed);
- `code-review-and-quality` returns **Approve** with no Required findings;
- a risk-lane change has the human second pair of eyes.

Failing any item leaves the branch in Build or Verify; it is not "ready to open
a PR". The full gate ends at the [pull request gate](#pull-request-gate), which
still needs the user's explicit yes before a push or `gh pr create`.

## Pull request gate

The agent never pushes the task branch or opens a pull request on its own. It
asks in one form — open it now or hold, plus the optional `notes` field — and
runs `git push` and `gh pr create` only after an explicit yes. One pull request
per ticket.

## Merge gate

A green suite and an approving review are necessary, not sufficient. Merge only
when `code-review-and-quality` returns **Approve** with no Required findings,
every check is green, and the user explicitly approves the merge in the session.
The agent proposes the command; the user decides. Never self-merge, and never
treat a plan approval or a green check as merge approval.

## Generated artefacts

Mark generated files in `.gitattributes` (`-diff linguist-generated`) and review
the count, not the file. Migration SQL stays in scope: a generated down-migration
can drop data. A snapshot nobody reads is not a review.

## After merge

Smoke the changed surface where one exists. If it fails, revert first and
diagnose after; a broken integration branch blocks every other change.
