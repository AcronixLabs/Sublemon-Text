# Sublemon 0.01

Sublemon 0.01 is an early release of an original Rust desktop text editor. It
includes a native workspace UI, syntax coloring, lightweight local language
features, and platform packaging for the artifacts listed below.

## What’s included

- Native desktop interface with project folders, a file tree, tabs, editor
  gutter, scrolling, minimap, status bar, menus, and dark/light palettes.
- Welcome screen on first launch, with the most recently opened project
  restored on later launches.
- Native file and folder pickers, including Save and Save As dialogs.
- Text editing with bracket and quote pairing, selected-text wrapping, closer
  skipping, and Markdown preview (`Ctrl+Shift+V`).
- Independently implemented syntax coloring and file/folder icons. Material
  Icon Theme assets are MIT-licensed and attributed in the repository.
- Inline completion suggestions, plus local-document hover, definition,
  references, symbols, and unmatched-delimiter diagnostics from the bundled
  `sublemon-lsp` service. The service uses lexical scans; it is not a compiler
  or type checker and does not start external language servers.
- A wgpu-backed renderer and a lightweight large-file loading path.

## Downloads

The repository’s `Releases/` directory currently contains these build files:

- `sublemon_0.1.0-1_amd64.deb` — Debian/Ubuntu package
- `sublemon-0.1.0-1.x86_64.rpm` — RPM package
- `sublemon-windows-x86_64.zip` — Windows x86_64 archive, including the
  `sublemon.exe` and `sublemon-lsp.exe` binaries
- `Sublemon-0.01-universal-unsigned.dmg` — universal Intel/Apple Silicon macOS
  disk image; unsigned
- `Sublemon-0.01-android-arm64.apk` — Android arm64 APK, signed with a
  one-off self-signed debug certificate

An Arch package is not included in this set. The Arch CI packaging job failed
in the latest recorded workflow run, so no Arch build is claimed here. These
files are staged in the repository workspace; this note does not indicate that
a GitHub Release has been published.

The APK is a local build and has not been installed on a device or emulator.
Its one-off debug signing certificate is not included, so it is not suitable
for store distribution or future in-place upgrades. The CI job is configured
to produce a separately unsigned APK; that job has not yet completed. Android
currently opens a new document in private app storage, without the system
document picker for importing or exporting files.

## Known limitations

- Very large documents can still feel slow while editing or scrolling because
  the current editor widget lays out the full active buffer. The faster loading
  path does not remove that limitation.
- Rust syntax coloring is retained through 1 MiB. Other formats use plain text
  above 64 KiB; line wrapping is disabled for files above 64 KiB.
- The local language service skips synchronization and diagnostics for
  documents larger than 512 KiB and does not index unopened files.
- The macOS image is unsigned and has not been exercised on a Mac in this
  release workflow.

## Build notes

Sublemon is an independent clean-room implementation. It does not include
Sublime Text source, runtime, packages, or language-server ecosystem. See
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) for dependency licenses and
asset attribution.
