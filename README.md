# Jetril for Windows - Preview 20 development

Jetril is an independent fork of [Mister Download Manager](https://github.com/anefzaoui/misterdownloadmanager). It can split a supported file across Wi-Fi, Ethernet and USB tethering. One connection is enough for ordinary downloads. The server must support byte ranges for bonding, and combining connections can be slower on some networks.

**Modified 19 December 2026.** This source snapshot packages the 0.5.2-based Jetril changes, including the Windows dashboard, multi-adapter range scheduling, adapter budgets, persistent transfer graphs, Link Grabber recovery, page import and a local signed update flow. See [Changes and licensing](NOTICE.md). Original credits and warranty notices remain in place.

## Using the Preview 20 workspace

Paste a batch with **Ctrl+V** and review the links in Link Grabber. Expand a package to select individual files. Use **Pause package** for that group, or **Pause shown** when a filter limits the list. **Pause file** and **Resume file** control a single part in an expanded package. Starting the queue keeps manual pauses in place during the session. **Pause all** affects the entire queue. When every pending file is paused, **Resume all** releases those pauses.

Open Settings to configure network bonding, destination folders and browser integration. Narrow windows use tabs in place of the settings sidebar.

## Earlier release (Preview 14)

The downloads below predate the Preview 20 interface.

[Windows x64 Setup](https://github.com/Aaromal-Kalvium/jetril-download-manager/releases/download/preview-14/Jetril-Preview-14-Windows-x64-Setup.exe) | [Portable ZIP](https://github.com/Aaromal-Kalvium/jetril-download-manager/releases/download/preview-14/Jetril-Preview-14-Windows-x64-Portable.zip) | [Source and checksums](https://github.com/Aaromal-Kalvium/jetril-download-manager/releases/tag/preview-14)

Preview 14 is a test build without a publicly trusted Windows signature. Read the [open dependency findings](VULNERABILITIES.md) and verify SHA256SUMS.txt before use. Setup installs for the current user. For portable use, extract the entire ZIP to a writable folder and keep data beside Jetril.exe. Keep a backup of existing profiles before upgrading. Previous batch reviews can be imported. Older versions cannot read reviews saved in this preview.

## Review a batch

Paste one URL per line in Add download. If the clipboard includes surrounding text, use **Extract links from text** to replace it with the detected URLs. For public HTTPS listings, **Collect from pages** scans up to 20 addresses and keeps unexpanded links for review. Editing the input cancels collection. The combined limit is 2,000 links and four million URL bytes.

Choose **Review and choose folder**. With link checks enabled, only selected ready files can start. **Retry unresolved** checks problem links again and leaves successful checks alone. A browser challenge may need manual verification or a fresh direct link. A successful check cannot guarantee that a URL will still work later.

## Browser extension

[Link Grabber 1.1](extension/jetril-grabber/README.md) adds **Send to Jetril** with the Preview 15 installer. Portable builds and [Link Grabber 1.0.1 for Preview 14](https://github.com/Aaromal-Kalvium/jetril-download-manager/releases/tag/link-grabber-v1.0.1) support clipboard import with **Ctrl+V**.

## Help build Jetril

We are looking for a **volunteer technical co-maintainer** with Rust and Windows networking experience. Start with a review or a reproducible test. [Find an opening or task](https://github.com/Aaromal-Kalvium/jetril-download-manager/issues?q=is%3Aissue+is%3Aopen+label%3A%22help+wanted%22) and see [how reviews work](CONTRIBUTING.md). This is an unpaid community project. Testers with one network are welcome.

## Build an isolated Windows copy

Use a 64-bit Windows machine with Rust stable (1.95 or newer, MSVC toolchain), Visual Studio C++ Build Tools, a Windows SDK and Git. Run PowerShell from this directory. The first build downloads registry and pinned Git dependencies. Fetching needs internet access.

~~~powershell
cargo fetch --locked
cargo build --locked -p mdm-app
New-Item -ItemType Directory -Force target/sandbox/data | Out-Null
Copy-Item target/debug/misterdownloadmanager.exe target/sandbox/Jetril.exe
./target/sandbox/Jetril.exe
~~~

Keep the sandbox separate from installed copies. The adjacent data folder enables portable mode. A normal developer build needs no signing key. The Cargo package name and binary stem are inherited from MDM. The dashboard version comes from tools/preview-version.txt.

## Where to start

- [Architecture and bonding](ARCHITECTURE.md) explains how transfers move through the app.
- [Contributing](CONTRIBUTING.md) lists tests and review requirements.
- [Security and releases](SECURITY.md) explains trust boundaries and pending release work.
- [Source audit](AUDIT.md) records what was checked and what still needs review.

The files under upstream/ describe the original project. Its installer, donation links, releases and issue tracker belong to MDM. Jetril has a [project issue tracker](https://github.com/Aaromal-Kalvium/jetril-download-manager/issues) and [release destination](https://github.com/Aaromal-Kalvium/jetril-download-manager/releases). The in-app updater accepts locally staged signed packages. Automatic online installation is disabled.

See [notice review](NOTICE-REVIEW.md) and [dependency scan](VULNERABILITIES.md). To rebuild the fork icons on Windows, run ./tools/icon/build-jetril.ps1 before building.

## Package a Windows preview

Use Python 3.11+, NSIS 3.13 and the Windows toolchain above. Start from a clean checkout. Use a fresh output directory outside the repository. Run the source checks before building. Release uploads are manual.

~~~powershell
python tools/check_source.py
$env:RUSTFLAGS="--remap-path-prefix=$env:USERPROFILE=/build -C link-arg=/PDBALTPATH:%_PDB%"
$env:CARGO_PROFILE_RELEASE_DEBUG="0"
$env:CARGO_PROFILE_RELEASE_LTO="off"
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS="16"
cargo build --locked --release -p mdm-app -p mdm-ipc
python tools/package-jetril.py target/release/misterdownloadmanager.exe ../Jetril-output
~~~

The packaging script uses Git to archive the exact checkout. For a source ZIP without Git history, build the executable with Cargo or check out the release tag to reproduce packaging. Run the installer smoke test in a disposable account and verify the portable profile before distribution.
