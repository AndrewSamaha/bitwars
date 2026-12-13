# Convoy orders

Status: Single-destination Convoy is implemented. Server-owned destination
chaining and Shift-release targeting parity are agreed but not yet implemented;
see [Destination chaining parity](destination-chaining.md), the follow-up for PR #87.

Select 2–256 owned mobile ships, choose **Convoy** or press **V**. The agreed target
is a plain click for one replacement destination, or Shift-clicks to enter an
ordered finite route. Release Shift to deselect Convoy without deselecting ships
or cancelling accepted destinations. Resupply and Build are not part of this rule.

The implementation must reuse the existing shared navigation/formation layers,
not copy Move/Sentry's backend route, movement, or recovery algorithms. The
follow-up's DRY requirement is part of acceptance, not optional cleanup.

Before the follow-up fix, every Convoy click still submits one replacement,
clears the members' local waypoint queues, and exits targeting immediately;
route appends are rejected by the current endpoint/engine. This is the baseline
to replace, not the target contract. Highlight-only or browser-executed chaining
is insufficient.

The server validates every member before claiming any action slot. Numeric entity
IDs determine a stable assignment to a centered grid aligned with the world axes.
Grid spacing is twice the largest hull radius plus one world unit. The initial
anchor is the centroid of the members' authoritative positions.

Members assemble at `anchor + offset`, each using its own content speed. Early
arrivals hold their exact slots. Once every member is ready, travel starts on the
following tick. The anchor advances at the minimum surviving member speed;
positions are derived from the anchor and fixed offsets. Convoy movement bypasses
ordinary velocity damping so spacing and shared speed remain exact. Ordinary
Move keeps its existing behavior.

For the implemented one-leg order, the clicked destination is the final anchor
position. With the follow-up route support, intermediate arrivals advance the
same finite order; only the final accepted endpoint finishes member actions and
dissolves it. A successful individual replacement
command detaches only its target ship. Destruction also removes a member. Existing
offsets and anchor remain stable; the minimum speed is recalculated. A convoy with
one remaining member continues to its destination; an empty convoy dissolves.

## Laser fire during movement

Move and Convoy orders allow opportunistic laser fire at hostile targets within
both acquisition and weapon range. Target choice remains deterministic and uses
the existing cooldowns and operating-supply checks. Combat does not change the
route, speed, velocity, formation, or order lifecycle; it never stops or pursues
a target during these orders. Contact attacks remain suppressed. Sentry and
Escort retain their existing combat interruption and pursuit behavior.

## Protocol and storage baseline

The representation below describes the existing single-destination implementation,
not completed append support. The follow-up must extend root-bound edits,
route/cursor persistence, and owner-only publication compatibly; ordinary
`REPLACE_ACTIVE` creation requests remain valid.

Protocol version 14 adds `IntentEnvelope.convoy`, containing `entity_ids` and
`destination`. The JSON command endpoint accepts:

```json
{
  "type": "Convoy",
  "entity_ids": [1, 2],
  "target": { "x": 500, "y": 600 },
  "client_cmd_id": "<UUIDv7>",
  "client_seq": 1,
  "policy": "REPLACE_ACTIVE",
  "run_id": "<current run ID>"
}
```

The envelope has one command ID and intent ID. Members occupy ordinary active
action slots, marked `convoy` in Redis reconnect tracking. Lifecycle events carry
`entity_id` to scope acceptance, cancellation, and completion to a member. An
unscoped rejection applies to the entire command. Member tracking is installed in
one Redis transaction.

Snapshots checkpoint convoy IDs, owner, anchor, destination, fixed slots, and
assembly/travel phase alongside entity positions. Engine recovery resumes saved
orders from that checkpoint and filters out members whose latest active tracking
shows a later replacement or completion. Orders created after the latest
checkpoint are not recovered; this feature does not change the engine's existing
checkpoint window. Browser disconnects do not stop an active convoy.

Snapshot JSON exposes convoy summaries only to the owning player's stream. The
game-query snapshot remains the administrative inspection surface. Server-owned
Convoy waypoint chaining is now in scope for the agreed follow-up. Persistent
fleet membership, obstacle avoidance, and rotating formations remain out of scope.
