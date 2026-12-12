# Delegated Development with Tesselate

Tesselate is the only way to delegate Bitwars work to agents. This includes
follow-up fixes and reviews. Workmux is retired for this repository. Plain
`git worktree` is still fine for a person checking out a PR or testing locally;
it is not an alternative way to dispatch agents.

## Start a run

1. Follow the installed `tesselate-workflow` skill for commands and request
   formats. If Tesselate or the skill is unavailable, report the blocker rather
   than falling back to another launcher.
2. Check for an existing run before launching another. For a new run, start
   from a clean checkout and use local `main` synced with `origin/main` as the
   base. Fast-forward `main` only; if it is ahead or diverged, stop and preserve
   the local commits rather than resetting or merging them.
3. Agree on observable behavior, acceptance criteria, and verification. Give
   workers the relevant [design idioms](idioms/README.md), requirements, and
   ADRs. Carry the [agent guidance](../AGENTS.md) on server authority, tick cost,
   and review into each applicable brief. Delegate independent slices in
   parallel; review their combined behavior as well as each slice.

## Drive and validate

- The human-facing driver sets scope, routes decisions, and reads evidence. It
  does not write fixes, run tests, or override human-owned approvals. Let the
  supervisor and Tesselate manage assignments, review, and integration.
- Start `continue` and `resume` as a detached background job, never in the
  foreground: they drive the run until it next needs a driver, and a foreground
  call that dies takes the supervisor with it. Workers keep their commits, but
  the round's result is not recorded and has to be resumed.
- Watch with `status`, not with a blocking wait. Report progress when the person
  asks; keep taking other work meanwhile. `feature await` is for unattended
  scripts, and a driver that blocks for a whole round cannot respond.
- One driver command at a time; a second `continue`/`resume` fails on the driver
  lock by design. With the default two-assignment cap, two-review gates sit at
  partial progress for a while — that is normal, not a stall.
- On a stop, inspect the recorded reason and route the correction through
  Tesselate. If the run cannot accept a correction, report the blocker and agree
  on recovery; do not switch orchestrators or silently skip a gate.
- Choose a validation command that covers the changed surfaces. For engine and
  web changes together, an engine-only check is not enough. If one command is
  required, use a checked-in validation entry point that runs the needed checks,
  or record which checks still need evidence. Report the tested commit, actual
  results, and unverified cases. A commit being submitted or reviewed is not
  the same as integration validation passing.
- Integrate on a separate feature branch, never local `main`. Publish only
  with the person's approval; GitHub PRs are how feature work reaches `main`.

## Worktrees and live services

Do not start the Bitwars app, engine, or Redis in task worktrees or run tests
that reset or mutate a shared game. Coordinate any live verification in the
integration worktree only. A worktree does not isolate Redis URLs, game IDs,
ports, or credentials. Read [the game query guide](game-query.md) before
inspecting or controlling a running game.

If the integration checkout needs local settings or retained content, use
Tesselate's approved integration-only provisioning. Do not copy secrets into
worker checkouts or put them in prompts, logs, or commits. Verify that
content and spawn config paths refer to the intended checkout. To restore a
saved game, preserve the exact retained `packages/content/.revisions` data it
references, including its manifests and bundles. Do not reset Redis or disable
restoration to work around missing revision data.
