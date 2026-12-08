# ToffeeTwirl Native (Windows and Linux)

A port of ToffeeTwirl's workbench to Rust: one native process drawn with GPUI, no Electron.
It is the start of a Windows build of ToffeeTwirl that uses a fraction of the Electron IDE's
memory, following [VSRustium](https://github.com/rokartur/vsrustium) (VS Code 1.148 rebuilt in
Rust on GPUI, which measures 488 MiB peak against VS Code's 1042 MiB on the same folder).

![Grace Dark](screenshots/editor-dark.png)

| | |
|---|---|
| ![Find in Files](screenshots/search.png) | ![Grace: Ask](screenshots/grace-ask.png) |
| ![Grace Agents, Auto](screenshots/grace-agents-auto.png) | ![Grace Light](screenshots/editor-light.png) |

## What it does today

- **Explorer**: the folder tree, read lazily (a folder is listed when you expand it).
- **Editor**: tabs, tree-sitter highlighting for Rust, JS/TS/TSX, Python, JSON, TOML, YAML,
  Markdown, HTML, CSS, shell, C/C++, Go and C#, line numbers, indent guides, find in file,
  undo/redo, save (`Ctrl+S`), dirty markers.
- **Find in Files** (`Ctrl+Shift+F`): honours `.gitignore`, skips binary files, click to jump.
- **Grace** (`Ctrl+Alt+G`), the same contract as the IDE's `grace` extension:
  - **Ask**: `cherrycola ask -` with the open file quoted as data (Enter on an empty box explains
    the file). The answer streams in; Stop kills it.
  - **Grace Agents, Plan and Auto**: the extension's own headless runner
    (`grace/bin/grace-agent.js`), unchanged, on Bun (or Node if Bun isn't installed).
- **Grace Dark and Grace Light**, generated from the extension's VS Code themes
  (`twirl-native/tools/gen_theme.py`), following the system's style at start; `Ctrl+Alt+T` flips it.
- The status bar shows the IDE's own memory (Task Manager's private working set on Windows).

Keys: `Ctrl+O` open folder, `Ctrl+W` close tab, `Ctrl+Tab` / `Ctrl+PgDn` next tab,
`Ctrl+B` side bar, `Ctrl+Shift+E` Explorer, `Ctrl+Q` quit.

Run it: `ToffeeTwirl.exe [FOLDER] [FILE...]` (`twirl-native` on Linux).

## Not yet (in order)

1. VS Code extensions. VSRustium's way: VS Code's own extension host, unchanged, as one Bun
   process per window, started after the first frame and spoken to over upstream's RPC protocol.
   Open VSX for the gallery.
2. Integrated terminal (ConPTY on Windows).
3. Grace Agents' Build mode (step-by-step review with diffs) and the Agent Home.
4. Command palette, Quick Open, settings UI, Git view, split editors, an installer.

## How it saves memory

The techniques are VSRustium's (its `ARCHITECTURE.md` and `docs/performance.md`), applied here:

1. **One native process instead of Electron's process tree.** The Electron IDE is a main
   process, a renderer with a full Chromium and V8 heap, a GPU process, utility and network
   processes, a shared process and a Node extension host (9 processes at idle). The native
   build is one process: Rust, with GPUI drawing straight to DirectX 11 on Windows and Vulkan on
   Linux. No DOM, no CSS engine, no JavaScript heap for the UI.
2. **Retained-mode drawing (GPUI Fast).** The same GPUI fork VSRustium draws with: a frame
   redraws only the views that changed.
3. **Work in proportion to what is in view.** Lists (Explorer, search results) lay out only the
   rows on screen (`uniform_list`); the editor shapes only visible lines; the Explorer reads a
   folder only when it is expanded and keeps the listing until the folder changes.
4. **One live editor.** A background tab is a path and a cursor, plus its text only if it has
   unsaved edits. Its syntax tree and layout are rebuilt when it comes back, so ten open files
   cost about what one does (see the numbers).
5. **JavaScript only on demand, on Bun.** Code that already works in JS is not rewritten: Grace
   Agents runs the extension's own runner in a separate Bun process that starts when you give it
   a task and exits when it is done. The idle IDE has no JavaScript runtime in it at all.
6. **Nothing waits on the UI thread.** Search, Grace and process output run on background
   threads and come back through GPUI tasks.
7. **Release profile**: LTO, `panic = "abort"`, stripped.

## Memory, measured

Method (as VSRustium's `port/tools/bench`): start the app on the same folder and file, wait 30 s,
then sum memory over the app's whole process tree from outside. Scripts: `bench/measure_linux.py`
(PSS from `/proc/*/smaps_rollup`; PSS splits shared pages between processes, so the sum is the
real footprint) and `bench/measure_windows.ps1` (private working set, Task Manager's "Memory").

Linux x64, Xvfb, software rendering (Mesa lavapipe for GPUI, SwiftShader for Electron), the
ToffeeTwirl repo (428 files) as the folder, median of 5 runs (3 for 10 files), 2026-12-08:

| | ToffeeTwirl 1.140 (Electron) | ToffeeTwirl Native | Native / Electron |
|---|---|---|---|
| Processes | 9 | 1 | |
| Footprint (PSS), 1 file open | 793 MiB | 176 MiB | **22%** |
| Footprint (PSS), 10 files open | 838 MiB | 175 MiB | **21%** |
| Peak footprint in the first 30 s | 1017 MiB | 176 MiB | 17% |
| RSS sum, 1 file (upper bound) | 1379 MiB | 179 MiB | 13% |

The goal was half. The native build is under a quarter, but it also does less: the Electron
number includes the extension host with the built-in extensions (Git, TypeScript, Grace…),
which the native build doesn't run yet. VSRustium, which does run them, lands at about half of
VS Code, so expect the native number to rise toward that as extensions arrive; the budget is to
stay under 50% of the Electron IDE with them.

Peak in a busy session (`bench/peak_linux.py`, same machine, median of 3, 2026-12-08): both
editors get the same keys: the folder with 11 files open (one of them 3.4 MB, 42,000 lines),
jump to its end and page through it, Find in Files for `function` (thousands of hits), cycle
through every tab twice, type 20 lines. PSS over the whole tree, sampled every 0.25 s.

| | ToffeeTwirl 1.140 (Electron) | ToffeeTwirl Native | Native / Electron |
|---|---|---|---|
| Processes | 11 | 1 | |
| Peak footprint (PSS) | 1225 MiB | 501 MiB | **41%** |

Most of the native peak is the large file's text and syntax tree. Electron ran in Restricted
Mode (untrusted folder), which keeps some extensions off and flatters its number; Find in Files
stops at 2,000 hits in the native build and 20,000 in Electron.

Windows x64 (GitHub's `windows-latest` runner, no GPU: GPUI draws with Direct3D 11 on the
Microsoft Basic Render Driver, Electron with its software fallback), same folder and file,
median of 3, 2026-12-08. ToffeeTwirl has no Windows Electron build, so the baseline is
VSCodium 1.140, which ToffeeTwirl is built from (it adds the `grace` extension):

| | VSCodium 1.140 (Electron) | ToffeeTwirl Native | Native / Electron |
|---|---|---|---|
| Processes | 10 | 1 | |
| Private working set (Task Manager's "Memory") | 1122 MiB | 31 MiB | **3%** |
| Working set (shared pages counted per process) | 1860 MiB | 72 MiB | 4% |
| Commit (private bytes) | 1396 MiB | 45 MiB | 3% |

The `ToffeeTwirl Native` workflow repeats this on every change and prints it in the run
summary, with a screenshot of the app on the runner ([this one](screenshots/windows.png)); it also uploads the Windows zip (9.7 MB, a 35 MB exe). On a PC with a real GPU the
driver adds its own memory to the native app, so expect more than 31 MiB there; the same is
true of Electron's GPU process.

## Build

Rust 1.100 (pinned in `twirl-native/rust-toolchain.toml`; GPUI Fast needs 1.98+).

```sh
cd native/twirl-native
cargo test --release
cargo build --release      # target/release/twirl-native(.exe)
```

Linux needs `libxkbcommon-x11-dev libxcb1-dev libwayland-dev libfontconfig1-dev libfreetype6-dev`.
Windows needs the MSVC build tools. Grace needs [CherryColaLLM](https://github.com/itsHarshDabas/CherryColaLLM)
(`cherrycola` on PATH) and, for Grace Agents, Bun or Node. The Windows zip has `grace/` next
to `ToffeeTwirl.exe`; a dev build finds `src/stable/extensions/grace` in the repo
(`TWIRL_GRACE_DIR` overrides both).
