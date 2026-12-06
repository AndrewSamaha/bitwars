# UX-009 — Let text input own the keyboard

Gameplay shortcuts must not interfere with typing. WASD and arrow keys pan the map when gameplay has focus, not while typing in the terminal or another text field. [Camera controls](../../milestones/m5/m5-camera-worldspace-mapux.md#1-client-camera-m51)

## Review checks

**Apply to:** gameplay shortcuts that overlap text editing or navigation. Test the terminal and each distinct editable surface in scope. Include a fixture where the gameplay shortcut would otherwise be enabled.

| Rule | Observable pass condition |
| --- | --- |
| UX-009.a | With an editable focused, type a sequence containing the in-scope printable keys and press the in-scope editing/navigation keys. The text and caret behave normally for the field; no gameplay action, world selection change, or camera movement is triggered. |
| UX-009.b | With the game focused and no conflicting action or child shortcut active, hold each WASD and arrow key in turn. The camera moves in the corresponding direction during a rendered update and stops after keyup. |
| UX-009.c | Start panning, then move focus into an editable before releasing the key. The camera stops panning while the editable owns focus. |
