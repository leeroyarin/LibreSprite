# U12 native runtime checks

[Task card](tasks/U12.md) · [Project handoff](../../HANDOFF.md)

## Windows

| OS and revision | Actual native result |
| --- | --- |
| Windows 10 Home x64 build 19045, U08 commit bd521a579 | The development build from the clean c93f28971 export plus the seven verified U08 blobs created a real SDL3 and OpenGL desktop window twice. Each launch opened a disposable copy of the sample ASE and closed via the native window message with exit code 0. |
| Same build, isolated APPDATA profile | The first launch imported 67 × 43 new-sprite defaults and the Light theme from a LibreSprite-format profile. The archived INI matched the source and Recent Files pointed to the test ASE. The second launch retained the preferences and recent entry. The ASE hash stayed the same across both cycles. |
| Windows 10 x64 build 19045, older preview commit 6ff17af17 | The earlier interactive results in HANDOFF.md cover pencil drawing, keyboard Undo, toolbar Redo, native Save As and Open, reopening Recent Files, Save a Copy, and Save/Discard/Cancel. Repeat Last Export and the saved ASE and its copy were compared at the pixel level. Repeat on the current revision before closing U12. |

The current run used native process and window APIs. Live drawing, undo/redo, native file dialogs, drag and drop, file association, and interactive Preferences, shortcut capture, and theme changes still need a current-revision run.

## macOS and Linux

Native runtime evidence is pending. This host has Windows 10 and no usable macOS or Linux desktop runner. The only WSL distribution listed was stopped Docker Desktop. The Rust CI matrix builds and tests across operating systems. Record actual desktop results here for both platforms, including drawing, undo/redo, save/reopen, and the applicable workflows in the task card.

## Automated verification

The Windows U08 source checks were workspace formatting, strict all-feature/all-target UI and Studio Clippy, and 97 UI and Studio tests. Keep the automated suite evidence separate from the native results above.
