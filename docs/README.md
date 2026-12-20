# Project Documentation

Last updated: 2025-09-25 18:36:05 -0400

This directory contains specifications, designs, and decision records for the project.

## Index

- Requirements
  - [Client input action mapping (v1 draft)](./requirements/configurable-keyboard-controls.md)
  - [Destination chaining parity: Move, Sentry, and Convoy](./requirements/destination-chaining.md) - Agreed PR #87 follow-up; Resupply and Build excluded.
  - [Entity Intent System Requirements](./requirements/entity-intents.md)
  - [Entity acceleration and braking](./requirements/entity-acceleration.md) - Proposed: authored per-type acceleration with braking and a floor speed.
  - [Entity acceleration squad](./requirements/entity-acceleration-squad.md) - Proposed Tesselate squad, gates, and delegated Driver/Supervisor authority.
  - [Entities and Abilities Requirements](./requirements/entities-and-abilities.md)
  - [Localized Resources](./requirements/localized_resources.md)
  - [Procedural Solar Systems and Player Starts](./requirements/procedural-solar-systems.md)
  - [Depot Logistics and Physical Supply Lines](./requirements/depot-logistics.md)
  - [Player gameplay-event history](./requirements/gameplay-event-history.md)
  - [Resource field deprecations](./requirements/resource-field-deprecations.md)
- Architecture Decision Records (ADRs)
  - See [docs/adr/](./adr/)
- [Design idioms](./idioms/README.md)
- [Delegated development with Tesselate](./tesselate-workflow.md) - Driver-authored
  squads, opt-in supervision, recovery, and scoped validation; use the installed
  `tesselate-workflow` skill for command formats.
- [Tesselate handoff retry retrospective](./retrospectives/tesselate-handoff-retry-2026-12-14.md) - Implementation, parallel review, validation evidence, and the blocked correction dispatch.
- [Tesselate correction evidence retrospective](./retrospectives/tesselate-correction-evidence-2026-12-14.md) - Approved recovery, passing re-reviews, and the multi-finding regression evidence mismatch that stopped delivery.
- [Tesselate acceleration launch retrospective](./retrospectives/tesselate-acceleration-launch-2026-12-17.md) - Six failed intake attempts: request-schema, goal-size, base-branch, stale-intent, and credential defects.
- Production
  - [Hosting Options and Cost Estimates](./production/hosting.md)
- Glossary
  - See [Glossary](./glossary.md)
- Milestones
   - [Roadmap Overview](./milestones.md)
   - [M0: Hello-RTS — Single Unit Click-to-Move](./milestones/m0-hello-rts.md)
- Tools
  - [Schema Check (script and CI)](./tools/schema-check.md)
  - [Intent CLI](./tools/intent-cli.md)
  - [Latency Probe](./tools/latency-probe.md)
  - [Redis to Files](./tools/redis-to-files.md)
  - [Chaos Harness (M2)](./tools/chaos-harness.md)

## Client notifications

See [One event, multiple cues](./idioms/one-event-multiple-cues.md) for the browser event, sound effect, toast, Terminal log, and minimap delivery contract.

## Contributing to Docs

- Prefer small, focused documents under `docs/` and group related topics into subfolders like `docs/requirements/` and `docs/design/`.
- For key, long-lived decisions, add an ADR in `docs/adr/`.
- Keep documents dated and list any open decisions at the bottom.

## Style

- Use Markdown headings, code fences, and reference paths (e.g., `docs/requirements/entity-intents.md`).
- Keep diagrams (if any) lightweight and include sources.
- Favor concise sections with clear acceptance criteria and “Open Questions”.

## Next Docs to Add (suggested)

- `docs/design/intent-data-model.md` — schemas for intents, queues, and action state.
- `docs/design/intent-networking.md` — client↔server contract, ordering, idempotency.
- `docs/adr/` entries for: resource reservation policy, determinism strategy, networking protocol shape.
