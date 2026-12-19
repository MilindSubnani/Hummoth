# Optional Windows x64 installer and uninstaller

This directory builds a per-user setup package for the native player. It does not replace the existing release workflow. The two Windows tools use WinForms and WebView2. The player keeps its Rust renderer.

## Build

Use PowerShell 7 on Windows x64 with the Rust MSVC toolchain, .NET Framework 4.8, and WebView2 Runtime. Run from the repository root.

~~~powershell
cargo build --release --locked --manifest-path native/Cargo.toml --bin mochy-native
$setup = "windows/Mochy-Desktop-Installer-Kit/windows"
& "$setup/build.ps1"
& "$setup/Verify-R8.ps1" -Installer ./dist/Mochy-Desktop-Setup-x64.exe
~~~

The first build downloads the pinned WebView2 SDK from NuGet if missing. The build checks its archive digest and Microsoft's signatures on the runtime libraries. To package a different build, pass `-Player` with the path to an unsigned x64 player. The packaging script verifies the embedded player digest and checks all five application executables for an empty PE certificate table and a Windows status of `NotSigned`. The resulting package is for testing. Windows can display an unknown publisher warning.

## What changes on the machine

1. Setup selects a local destination, checks the player hash, and installs Mochy.exe, Mochy.locale and Uninstall.exe. It creates a Start menu shortcut and an optional desktop shortcut. Windows Settings uses the current user's Uninstall entry for MochyDesktop.Unified.
2. Setup offers English, Latin American Spanish, Brazilian Portuguese, French and Korean. Spanish maps to `es` in the player. Existing libraries keep their language preference, including System. Open Mochy hides setup first and closes it once Windows starts the process. A failed launch returns to setup.
3. Removal reads the active profile language once, falls back to the installer seed for a missing library and uses English for an unknown language. It blocks when Mochy is running. Progress follows preparation, file removal, shortcut removal and finalization.
4. The default removes verified program files and matching shortcuts. Music, profiles, playlists, history, settings and downloads stay in place. The separate unchecked option and confirmation apply to **all registered Mochy profiles in the current Windows account**, including profiles shared with another installation. Confirming this permanently deletes recognized local library and preference metadata, device links, indexes and verified cover cache entries. It does not remove cloud data.
5. Unknown files, downloads, personal images, modules and unrecognized cache entries are left alone. A locked or unexpected file may block removal. Close Mochy, including the system tray, and retry. If necessary, restart Windows manually. Removal does not force a reboot or terminate the player. A player changed by an independent update may need a matching reinstall. The temporary uninstaller launcher may remain in the Windows temp directory.

## Removal preview (R8, Spanish)

| Options | Progress | Completion |
| --- | --- | --- |
| ![Keep data by default](screenshots/keep-data.png) | ![Removing Mochy](screenshots/removal.png) | ![Data preserved](screenshots/finish.png) |

## Test

Run the JavaScript tests with Node 22 or newer. Run native tests with a disposable Windows profile. The test build uses a separate registry key and temporary destinations. Do not run the release uninstaller against your working installation to test data removal.

~~~powershell
foreach ($kit in "Installer", "Uninstaller") {
    Push-Location "windows/Mochy-Desktop-$kit-Kit"
    try { node --test tests/*.test.mjs } finally { Pop-Location }
}
& "$setup/build.ps1" -Test
& "$setup/qa-r8/Tests.exe"
& "$setup/qa-r8/RemovalTests.exe"
~~~

Build and test sequentially. The build scripts share intermediate files. Handled errors can be rolled back before commit. A power loss or forced termination is outside that guarantee.
