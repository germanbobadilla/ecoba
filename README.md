# ecoba

A macOS disk cleanup app in Rust (egui). Short for *escoba*, Spanish for broom.

## Install

1. Download `ecoba.dmg` from the latest release and open it.
2. Drag ecoba onto the Applications folder.
3. Open ecoba. It is not notarized by Apple yet, so macOS blocks it the first
   time: go to System Settings > Privacy & Security and click Open Anyway.

Works on Apple silicon and Intel Macs, macOS 11 or later.

## Build

    ./bundle.sh && open ecoba.app     # build and run
    ./dmg.sh                          # build the installer, ecoba.dmg
    cargo run --release -- --scan     # list what it finds, change nothing
    cargo test

## What the labels mean

- **Safe**: rebuilt or downloaded again automatically.
- **Review**: may be hard to get back.
- **Your file**: only ever moved to the Trash.
- **Info**: reclaim it with the tool named in the note.

Settings (Cmd+,) cover scheduled scans, project folders, an "Always keep" list and
appearance. They live in `~/Library/Application Support/ecoba/settings.json`. A
schedule adds `~/Library/LaunchAgents/local.ecoba.scan.plist`; choosing Off removes it.

`swift assets/icon.swift assets` redraws the app icon.

Nothing is selected by default, and every cleanup asks first. What is offered is
decided in `src/scan.rs`; the deletion checks are in `src/clean.rs`.
Sweeping a folder (`src/tidy.rs`) only moves files. It never overwrites or deletes one,
and saves an undo list before it starts, in `sweeps.json` next to the settings.

`tests/safety.rs` tries to make it remove things it should not. After changing what
ecoba finds or removes, extend it with the prompt in `tests/SAFETY_PROMPT.md`.

## Credits

Developed by [German Bobadilla](https://germanbobadilla.com). Released under the
[MIT license](LICENSE): build your own version and change anything you like.
