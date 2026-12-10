# Chaining Move destinations

Select an entity with the Move ability and activate Move using its button in the
Entity Details panel or its assigned shortcut. A plain world click submits one
Move destination and deselects Move. To chain destinations, hold Shift and click
world locations in the order you want the entity to visit them. Each click
submits its destination without waiting for Shift to be released.

Releasing Shift after chaining deselects **Move** in the Entity Details panel.
It does not deselect the entity or cancel submitted destinations. The next world
click follows normal selection behavior and sends no Move destination order
unless the player activates Move again.

## What counts as a click

A world click is the pair of a press and its matching release at the same
location. A Move destination is submitted only when both events qualify:

- **Move is selected at press.** Activating Move after the press, or finishing a
  press that began with another action, sends nothing on release. A press that
  began outside Move stays a select, pan, or box gesture.
- **Shift is held at press and at release.** Releasing Shift between press and
  release discards that click: no destination is submitted and nothing is
  cancelled. The press does not become an ordinary selection click either.
- **Escape cancels the click.** If Escape (or any other dismissal of the HUD
  action) happens between press and release, the click submits nothing, whether
  or not Shift is held. It does not fall back to selecting or replacing the
  route.

A cancelled or discarded click leaves the selection and every submitted
destination as they were. It does not send an order, and it does not cancel
pending work; the player recovers by clicking again.

## Review checks

| Gesture | Expected behavior |
| --- | --- |
| Activate Move and plain-click a valid world location. | One destination is submitted, and Move is no longer selected. |
| Activate Move once, then hold Shift and click two distinct world locations. | One destination is submitted per click, in click order. Move remains selected while Shift is held. |
| Release Shift after the two clicks, then click a third world location. | Move is deselected on keyup, the entity remains selected at that point, and no submitted destination is canceled. The third click sends no Move destination order. |
| Activate Move, hold Shift, press on a world location, release Shift, then release the mouse without moving. | No destination is submitted. Move is no longer selected, the entity stays selected, and submitted destinations are unchanged. |
| Complete a chain, then press Shift on a third destination, release Shift, and release the mouse without moving. | No destination is submitted. Move is no longer selected and the earlier destinations stay. |
| Activate Move, press on a world location, press Escape, then release the mouse. | No destination is submitted and the selection is unchanged. Shift held or not makes no difference. |
| With nothing selected in Entity Details, press on a world location, activate Move, then release the mouse. | No destination is submitted, whether or not Shift is held. |
