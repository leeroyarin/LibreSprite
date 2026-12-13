# Pixelee Studio desktop packages

Build a package on its native host using Rust 1.95, PowerShell 7, and the platform's SDL3 build dependencies. Both release profiles pass through the desktop dependency gate before packaging. Use `-Features desktop` for the editor or `-Features desktop,scripting` for the editor with JavaScript. Run from the repository root.

```powershell
./packaging/pixelee/package-desktop.ps1 -Features desktop,scripting
```

Windows x64 requires Inno Setup 6.4.3. Put `ISCC.exe` on PATH or pass its full path as `-InnoCompiler`. The installer registers Open With for `.ase` and `.aseprite` in the current user's profile. Debian-family Linux requires `dpkg-dev`. Install the resulting `.deb` with `apt install ./<package>.deb`. The package includes the desktop entry, MIME registration, thumbnailer, and MetaInfo. On macOS, extract the ZIP and copy `Pixelee Studio.app` into Applications. The candidate bundle uses an ad hoc signature.

Packages and SHA-256 files go to `target/pixelee-packages` by default. Use a clean output directory for each profile's installation check. Each package includes its profile, dependency audit, available dependency notices, upstream credits, and the font license.

```powershell
./packaging/pixelee/check-package.ps1 -PackageDir target/pixelee-packages
```

Run the package check on a clean account or disposable host. It checks the installed app identity, file association metadata, bundled notices, and batch export. Then use a disposable sprite for live verification. Open it from the platform file manager, draw, save, close and reopen, and compare the saved pixels. Record the OS, package profile, and tested revision in U13. The package workflow produces verification artifacts.
