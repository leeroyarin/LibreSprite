# Pixelee Studio for Android

The Android activity opens sprite files through the Storage Access Framework. Touch strokes and Undo/Redo go through the shared Rust editor. The current host presents the first frame and starts with the editor's default layer. **Save ASE** asks the storage provider to create a new editable file. The editor marks the document saved after the provider closes the output stream successfully. Provider behavior controls publication of the new file.

## Build and install the debug app

Use Rust 1.95, Android SDK platform 35, NDK 28.2.13676358, Gradle 8.13 and JDK 17 or 21. Set JAVA_HOME to the JDK. The Windows build helper takes the SDK path and the Gradle launcher.

```powershell
rustup target add x86_64-linux-android aarch64-linux-android
./crates/pixelee-android/build-apk.ps1 -Sdk $env:ANDROID_HOME -Gradle gradle.bat -Abi x86_64
adb -s emulator-5554 install -r crates/pixelee-android/android/app/build/outputs/apk/debug/app-debug.apk
```

Use the emulator serial reported by adb devices. Build with `-Abi arm64-v8a` for an ARM64 device. Use a disposable sprite for device testing. The debug APK installs under `io.github.leeroyarin.pixeleestudio.debug`.
