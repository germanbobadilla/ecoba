# ecoba

A macOS disk cleanup app in Rust (egui). Short for *escoba*, Spanish for broom.

    ./bundle.sh && open ecoba.app     # build and run
    cargo run --release -- --scan     # list what it finds, change nothing
    cargo test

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
