# Sublemon Project Specification

## 1. Product definition

Sublemon is an original, clean-room text editor written in Rust. The project
aims to provide a compact coding workspace with a familiar menu bar, project
tree, file tabs, editable text surface, syntax colors, navigation aids, and a
status bar. The product name and interface branding are Sublemon. The
repository's user-provided `icon.png` is the approved Sublemon application
icon.

The current product is an early desktop editor with experimental Android
packaging. Desktop development targets Linux, Windows, and macOS. A local
Android arm64 APK now exists, but has not been installed or launched on a
device.

## 2. Product and implementation boundaries

- All application code, interface styling, behavior, and Sublemon-specific
  resources are authored independently.
- Sublime Text is a functional and visual reference only. Do not copy, translate,
  decompile, or adapt its source or runtime, or use extracted installations,
  package archives, disassembly, bundled themes, or bundled icons as source
  material.
- Do not bundle or execute Sublime packages, third-party editor packages, or
  external language-server ecosystems. The earlier syntax-data exception has
  been withdrawn.
- `SUBLIME_TEXT_FEATURES.md`, official public documentation, and other public
  descriptions can inform feature behavior, but implementation and assets must
  remain original or appropriately licensed.
- The UI may reproduce visible standard editor layout and styling closely, as
  requested, while keeping the Sublemon identity and its own assets.
- Prefer safe Rust and modular components. Keep interface state, document
  handling, language features, and packaging concerns separate as the code
  grows.
- Record licenses and attribution for dependencies and third-party assets in
  `THIRD_PARTY_NOTICES.md` and the applicable asset notices.

## 3. Technology and repository structure

| Area | Current implementation |
| --- | --- |
| Language/build | Rust, Cargo, edition 2024 |
| Desktop GUI | eframe/egui with the wgpu renderer |
| Document model | `src/document.rs` |
| Main desktop entry | `src/main.rs` |
| Android shared-library entry | `src/lib.rs`, exporting `android_main` for NativeActivity |
| Main app and workspace UI | `src/app.rs` |
| Recent-project persistence | `src/app_state.rs` |
| Visible-line metrics | `src/editor_metrics.rs` |
| Original syntax coloring | `src/syntax.rs` |
| Editor-side language service client | `src/lsp.rs` |
| In-tree lexical LSP server | `src/lsp_server.rs` and `src/bin/sublemon-lsp.rs` |
| Release automation | `.github/workflows/release-builds.yml` and `release.sh` |
| Arch package | `packaging/arch/PKGBUILD` |
| Linux launcher | `assets/linux/sublemon.desktop` |
| Project plan and guardrails | `PLAN.md` and `AGENTS.md` |
| Dependency/asset notices | `THIRD_PARTY_NOTICES.md`, `assets/material-icon-theme/ATTRIBUTION.md` |

`src/main.rs` builds the normal desktop editor and also accepts `--lsp-server`
to run the protocol server in the development fallback path. A separate
`sublemon-lsp` binary provides the language service in release builds. The
Android library shares the app modules and provides Android's required native
entry point; it is not the desktop executable.

The project tree uses Material Icon Theme assets v5.39.0 under its MIT license.
The source SVGs, rendered PNG icons, association data, license, and attribution
are kept under `assets/material-icon-theme/`. The Android launcher icon is
derived from the approved root `icon.png` and stored in `android/res/`.

## 4. Main desktop experience

### 4.1 Workspace shell

The native window is titled **Sublemon** and displays these main regions:

- A top menu bar with File, Edit, Selection, Find, View, Goto, Tools, Project,
  Preferences, and Help menus.
- A project sidebar showing workspace roots, nested folders, and files with
  type-specific icons. Folder rows can expand or collapse. The sidebar can be
  resized or collapsed.
- A tab strip with back/forward navigation controls, open document tabs, close
  controls, a new-tab control, and a tab overflow control.
- An editor surface with a line-number gutter, scrolling text, syntax colors,
  and a minimap/status presentation where enabled.
- A bottom status bar with cursor line/column, branch indicator, tab size,
  encoding, language, and diagnostics information.
- Dark and light palettes controlled through View → Light Theme.

The intended visual direction is close matching of the supplied editor
reference: spacing, proportions, typography, colors, and selection states are
implemented in Sublemon code. Screenshot comparison tools are documented in
`SCREENSHOT_TESTING.md` and implemented in `scripts/ui_screenshot_test.py`.

### 4.2 Welcome and session restore

On a first run with no saved recent project, the app displays a Welcome view.
That view offers Open Project, Open File, and recent project choices. Selecting
a file from Welcome opens its containing folder as the workspace. Once a
project is opened, the most recent existing project is remembered and restored
on a later launch.

The app-wide state is JSON in the Sublemon user data directory. The resolution
order is `SUBLEMON_DATA_DIR`, `XDG_DATA_HOME`, `APPDATA`, then a home-directory
`.local/share` fallback, followed by a `sublemon/state.json` child path. Invalid
state data is ignored and behaves as an empty recent-project list. Up to twelve
recent projects are kept.

### 4.3 Project roots and project settings

File → Open → Folder replaces the primary project root. Project → Add Folder to
Project adds another root. Workspace roots are stored in a project-local
`.sublemon.json` file. The project tree caches directory contents briefly and
scrolls independently. Directory expansion and traversal are implemented in
the app layer.

Project settings are local to the workspace. App-wide recent-project state is
separate. Project search, project-wide indexing, file watching, build tasks,
and full Git integration are not currently implemented.

## 5. Document and editing behavior

### 5.1 Document model

Each open document tracks an identity, revision, optional filesystem path,
UTF-8 text, dirty state, detected line-ending style, read-only status, and a
baseline file stamp. The stamp contains file size, modification time when
available, and a content hash.

Opening a file reads UTF-8 bytes, rejects invalid UTF-8 with an error, detects
LF, CRLF, or CR line endings, and normalizes the in-memory representation to
LF. Saving converts back to the detected original line-ending style. Normal
Save checks whether the file has changed on disk and cancels when the baseline
no longer matches. Save As refuses to overwrite a different existing path.
Read-only files are not overwritten. Revert reloads a file from disk.

Encoding support is currently UTF-8 only. There is no general legacy-encoding
conversion workflow, no rope/piece-table buffer, and no full crash-recovery or
autosave system.

### 5.2 Editing controls

Implemented editing behavior includes:

- New untitled documents and tab switching/closing.
- Native Open and Save dialogs on supported desktop platforms.
- Ctrl+S/Command+S for Save; Ctrl+O for opening a file.
- Quote and bracket auto-pairing, wrapping selected text in a pair, and skipping
  an already-present closing character.
- Enter indentation behavior for common block syntax.
- Undo/redo and select-all menu commands, plus cursor and selection support via
  egui's multiline text editor.
- Ctrl+Shift+V to toggle the Markdown preview.
- A close prompt for modified documents, with Save, Discard, and Cancel paths.

Editing interactions have had prior bug fixes for intercepted auto-pair edits
and Enter indentation. Continue to preserve dirty tracking, revision changes,
line metrics, and language-service synchronization for every edit path.

## 6. Syntax, navigation, and language service

### 6.1 Syntax coloring

Syntax coloring is an in-tree lexical scanner. It selects behavior using the
file extension and colors common constructs such as comments, strings,
keywords, numbers, names, and punctuation. It is deliberately independent of
third-party editor grammar packages. The scanner does not implement full
language parsers or compiler semantics.

The layout cache is keyed by document revision, path, width, and theme. Rust
syntax coloring remains enabled through 1 MiB. Other formats fall back to plain
text above 64 KiB. Wrapping is disabled above 64 KiB.

### 6.2 Built-in local LSP

When a workspace is open, the editor starts Sublemon's own local language
service. It uses stdio JSON-RPC/LSP framing and lexical scans. Implemented
capabilities include:

- Completion from identifiers in the open document plus a small keyword set.
- Hover text for local words.
- Local definition, declaration, type-definition, and implementation lookup.
- References and document symbols.
- Unmatched-delimiter diagnostics.
- Inline ghost-text completion presentation in the editor. Tab accepts the
  selected item; Up/Down cycle candidates; Escape dismisses them.

The service analyzes open documents only. It does not invoke external language
servers, compile code, perform type checking, or index unopened workspace
files. Documents above 512 KiB are skipped for synchronization/analysis.
Results are lexical and are not equivalent to a language-aware compiler or
parser.

## 7. Performance and reliability requirements

Large-file handling is an explicit requirement. File reads, decoding, hashing,
and initial line-metric construction use a worker path for large documents.
The gutter paints visible rows and avoids a duplicate saved-text copy. Large
files disable wrapping; other formats also stop syntax coloring above 64 KiB.
The LSP skips documents above 512 KiB.

The major remaining performance limitation is that egui's multiline `TextEdit`
still lays out the entire active buffer. Large files may remain slow during
editing and scrolling. A viewport-based editor backed by a rope or piece table,
with incremental line layout and syntax updates, is still required to meet the
sub-second open and responsive typing goals. Do not claim those targets are met
without timing representative files and recording the results.

Other reliability requirements include preserving text, line endings, and
external-change safety; keeping disk scans and expensive language work off the
UI thread; and retaining predictable Unicode, selection, undo, and input-method
behavior. GPU rendering accelerates drawing but does not by itself accelerate
file I/O, syntax scans, or full-buffer text layout.

## 8. Platform packaging and current Android path

### 8.1 Existing release workflow

The GitHub Actions workflow builds:

- Arch x86_64 `.pkg.tar.zst`
- Debian x86_64 `.deb`
- RPM x86_64 `.rpm`
- Windows x86_64 `.exe` binaries and `.zip`
- Universal Intel/Apple Silicon macOS unsigned `.dmg`
- Android arm64 unsigned `.apk`

The tagged `v*` release job collects successful platform artifacts and creates
a GitHub Release. A configured workflow or a file in local `Releases/` is not
proof of a successful build or published release. Check the corresponding
Actions run and release page before reporting availability. Prior recorded
release CI succeeded for macOS, while Arch failed and release publication was
skipped; the current Android path has not yet completed a build.

There is a version-label mismatch to resolve intentionally: Cargo and Linux
package metadata use `0.1.0`, while release naming uses `0.01`.

### 8.2 Android behavior and gaps

Android packaging uses a NativeActivity entry point in `src/lib.rs`, a Cargo
`cdylib`, `winit`'s Android NativeActivity backend, and `cargo-apk`. The
configured package is `com.acronixlabs.sublemon`, targeting arm64, with minimum
SDK API 23 and target API 35. The current UI starts an `Untitled.txt` document
in app-private storage and Save writes there.

The `rfd` native picker library does not provide an Android backend in this
configuration. Android Open File, Open Folder, and Save As system picker flows
are therefore absent. Arbitrary file import/export needs Android's Storage
Access Framework or another independently implemented Android bridge. A local
APK is staged at `Releases/Sublemon-0.01-android-arm64.apk`. It contains the
arm64 native library and launcher resources, and its v1 JAR signature verifies
against a one-off self-signed debug certificate. ADB could not start in this
environment, so it has not been installed or launched on a device. The signing
key is not included and is not suitable for store distribution or future
in-place upgrades.

The previous local Android build attempt installed the Rust target
`aarch64-linux-android`, but the environment check found no `ANDROID_HOME`,
`ANDROID_NDK_HOME`, `sdkmanager`, or `cargo-apk` during the first environment
check. These tools were installed temporarily to build the local APK; the
temporary SDK directory was later cleared. The configured CI Android job
produces a separately unsigned APK and has not yet completed a run.

## 9. Build and verification commands

Desktop development and host compilation:

```sh
cargo run --bin sublemon
cargo check --offline --all-targets
cargo build --release --locked --bins
```

The in-tree language service can be run directly with:

```sh
cargo run --bin sublemon -- --lsp-server
cargo run --bin sublemon-lsp
```

With Android SDK/NDK installed, the configured Android build command is:

```sh
cargo apk build --release --target aarch64-linux-android --lib
```

The Android workflow sets up SDK platform 35, build-tools 35.0.0, NDK
27.2.12479018, and the Rust arm64 target. Inspect the produced APK, its
manifest/resources/signature, and ABI before sharing it. Install and launch it
on an Android device or emulator to verify runtime behavior. Host `cargo check`
does not establish that Android linking or runtime works.

Do not run tests unless requested by the user. Formatting, compilation checks,
workflow syntax checks, APK inspection, and explicit platform smoke runs should
be recorded accurately, with no platform claimed as verified before it has
actually built and run.

## 10. Current project priorities

1. Install and launch the local Android arm64 APK on a device/emulator. Replace
   its one-off debug signature with a persistent distribution key before
   publishing through an app store.
2. Integrate Android system file open/save document pickers so users can work
   with files outside private app storage.
3. Rework the text surface around visible-line rendering and a scalable text
   buffer, then measure open, typing, scrolling, and memory on large files.
4. Continue exercising desktop editing, dirty-close, file-conflict, LSP, and
   project flows while preserving the clean-room boundary.
5. Resolve release version consistency and only publish artifacts that the
   corresponding workflow actually produced.

## 11. Project records

- `AGENTS.md` contains binding engineering and clean-room instructions.
- `PLAN.md` records the phased feature roadmap and milestone status.
- `HANDOFF.md` records immediate continuation guidance for the next session.
- `SESSION_LOG.md` records changes and verification by work session.
- `README.md` is the short user-facing usage and packaging guide.
- `RELEASE_NOTES.md` is the draft v0.01 release description.
- `SUBLIME_TEXT_FEATURES.md` is informational research, not implementation
  source.
