# UX-008 — Place spatial alerts on the minimap

For events that warrant a spatial alert, ping the relevant location. Keep the visual cue useful with audio muted. [Minimap pings](../../../CHANGELOG.md#added)

## Review checks

**Apply to:** event kinds explicitly designated to have a spatial alert and visible to the player. Use an in-range fixture away from map edges, with the expected event position different from the current camera center and other plausible event positions.

| Rule | Observable pass condition |
| --- | --- |
| UX-008.a | Trigger each in-scope event kind. A visible minimap ping appears centered on the map projection of the expected event position, within one CSS pixel for rounding. Record the expected source (for example, firing origin rather than target). |
| UX-008.b | Repeat with audio muted. The same visible ping still appears at the expected location; no sound is needed to locate it. |
