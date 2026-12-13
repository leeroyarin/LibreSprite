# U12 native runtime checks

[Task card](tasks/U12.md) · [Project handoff](../../HANDOFF.md)

## Windows

### Current interactive verification

Windows 10 Home x64 build 19045, clean source export of fbd625068, built with Rust 1.95.0 and `desktop,scripting`. Used a separate APPDATA profile, a transparent 48 × 48 fixture, the real Windows SDL3 desktop and common file dialogs, and exported PNG pixel comparisons.

| Workflow | Result |
| --- | --- |
| Pencil, Undo, Redo, Save | Pencil drag changed the transparent fixture within pixel bounds (14, 10)–(26, 18), exclusive at the upper edge. Keyboard Undo restored fully transparent pixels. Toolbar Redo restored the original painted RGBA bytes. Native Save As created the ASE, and an in-place Save persisted the changes. |
| Open, Recent Files, Save a Copy | The native Open dialog and the Home Recent Files button each reopened the ASE. The Save a Copy ASE decoded to the same RGBA as the original. |
| Export and close prompts | Native PNG export matched the saved sprite. Repeat Last Export included one additional unsaved pixel. Cancel kept the dirty tab. Discard preserved the original saved RGBA. Save on close committed a new pixel. |
| Preferences | Switching to Light updated the desktop and persisted to the isolated settings. Recording Ctrl+Shift+U reopened Preferences both immediately and after restarting the app. |
| File drop and association | A native Win32 WM_DROPFILES delivery opened the PNG and moved it to the top of Recent Files. Automated Explorer pointer drags did not open it. A direct OLE drag returned DROPEFFECT_NONE. The Explorer/OLE path remains open for independent confirmation. Windows associates .ase with Aseprite2 on this host. Pixelee installation and registration belong to U13. |

### Earlier runs

| OS and revision | Actual native result |
| --- | --- |
| Windows 10 Home x64 build 19045, U08 commit bd521a579 | The development build from the clean c93f28971 export plus the seven verified U08 blobs created a real SDL3 and OpenGL desktop window twice. Each launch opened a disposable copy of the sample ASE and closed via the native window message with exit code 0. |
| Same build, isolated APPDATA profile | The first launch imported 67 × 43 new-sprite defaults and the Light theme from a LibreSprite-format profile. The archived INI matched the source and Recent Files pointed to the test ASE. The second launch retained the preferences and recent entry. The ASE hash stayed the same across both cycles. |
| Windows 10 x64 build 19045, older preview commit 6ff17af17 | The earlier interactive results in HANDOFF.md cover pencil drawing, keyboard Undo, toolbar Redo, native Save As and Open, reopening Recent Files, Save a Copy, and Save/Discard/Cancel. Repeat Last Export and the saved ASE and its copy were compared at the pixel level. |

## Linux

Debian 12 x86-64 in a local Docker container, Rust 1.95.0, clean fbd625068 source export, and the desktop feature. The test used the real SDL3 X11 frontend with Mesa software OpenGL, Xvfb, and Openbox. The input driver sent X11 pointer and keyboard events. The isolated runtime passed pencil drawing, toolbar Undo and Redo, in-place save, native window close, and reopening the ASE with a persistent Recent Files entry. The PNG comparison found a stroke in bounds (10, 13)–(18, 18), fully transparent pixels after Undo, and exact equality with the first saved painted RGBA after Redo. Faster input and the initial Xvfb wrapper needed retries before the passing run.

The Linux Zenity file picker fallback also passed native Open and Save As in the X11 session. Open updated Recent Files to the selected ASE. The Save As output decoded to the same painted RGBA. The XDG portal picker was outside this run.

## macOS

Native runtime evidence remains pending. No local or repository-attached macOS desktop runner was available. The reviewed macOS GitHub Actions run on c93f28971 stopped at the headless release audit and supplies no interactive runtime evidence for fbd625068. On a native desktop, run pencil, Undo, Redo, save/reopen, and the platform file dialogs against a disposable copy of an ASE fixture.

## Automated verification

The Windows U08 source checks were workspace formatting, strict all-feature/all-target UI and Studio Clippy, and 97 UI and Studio tests. Keep the automated suite evidence separate from the native results above.
