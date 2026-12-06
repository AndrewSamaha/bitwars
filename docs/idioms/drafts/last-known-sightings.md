# UX-011 — Treat fog-of-war sightings as last known, not live

Let current sightings replace remembered ones. Freeze remembered positions; clear them when the player can legitimately learn the entity is gone, not in response to unseen changes. [Fog-of-war presentation](../../requirements/entities-and-abilities.md#fog-of-war-knowledge)

## Review checks

**Apply to:** each player-facing surface that shows remembered entities. Inventory which surfaces and entity types retain a marker; don't require a world sprite for a type whose world presentation hides it under fog. Keep the viewer's map transform fixed or compare world coordinates.

| Rule | Observable pass condition |
| --- | --- |
| UX-011.a | See an entity, then lose vision. On surfaces that retain sightings, its marker stays at the last observed position when it moves unseen. It does not move, reflect hidden changes, or appear as a live sighting. |
| UX-011.b | Destroy the entity while unseen and keep the last observed location out of coverage. The retained marker does not disappear because of the unseen destruction. |
| UX-011.c | Reacquire the live entity at a different position: its current sighting replaces the remembered marker for that ID. No duplicate remains on the same surface. |
| UX-011.d | When destruction is witnessed, or the last observed location is observed empty and the entity is not seen elsewhere, the stale marker clears. Test both legitimate removal paths. |
