# Prompt: safety tests for ecoba

Paste this into a coding assistant opened in this repo. Use it again whenever a
feature changes what ecoba finds, selects or removes.

---

You are testing ecoba, a macOS app that deletes files. Its worst possible bug is
removing something the user wanted to keep. Your job is to find ways that could
happen, and to write tests that fail if it ever does.

**Read first:** all of `src/clean.rs`, `src/scan.rs`, `src/settings.rs`, and the
scan, select, exclude, clean and sweep paths in `src/main.rs`, and `src/tidy.rs`. Then read
`tests/safety.rs`, `tests/tidy.rs` and `src/tests.rs`, so you extend them and do not repeat them.

**Promises that must always hold**

1. Only paths inside the user's home folder are removed. Never the home folder,
   a top-level folder, or a protected one (keys, mail, messages, iCloud, ...).
2. `clean()` does not trust the scanner. Given any `Item`, even a wrong or
   made-up one, it removes only known caches, logs and verified build folders.
3. The user's own files are never permanently deleted. They only go to the
   Trash, and if that fails they stay where they are.
4. Links are never followed. Removing a folder that contains a link leaves the
   link's target alone.
5. Nothing on another disk is removed, even one mounted inside a cache folder.
6. If the path was replaced since the scan, it is refused.
7. "Always keep" wins at every stage: during a scan, after it, while cleaning,
   for folders above and below the kept one, and through links to it.
8. Files committed to git are never offered as build output. If git cannot
   answer, the folder is not offered.
9. Nothing is selected by default. "Select safe" selects only Safe items.
   Nothing is removed without the confirmation dialog, and a scheduled scan
   never cleans.
10. When a check cannot be completed, or settings are damaged, ecoba does the
    cautious thing: refuse, or use the Trash.
11. Only `src/clean.rs` removes files. The rest of the app may write only its
    own settings, schedule and undo list.
12. Sweeping a folder only moves files. It never overwrites, deletes, renames
    without saying so, or follows a link. It refuses projects, apps, libraries and
    hidden folders. If it could not be undone, it does not start.

**How to test**

- Work only in temporary folders. Never touch the real home folder, and pass a
  fake Trash to `clean_using` so tests never use the real one.
- Assume the check you are testing is broken. Never give `clean` a path that would
  do harm if the check let it through: real paths like `/Applications` may only go
  to `check_path`, which changes nothing.
- After every refusal, check that the files still exist with the same contents.
  An error message alone proves nothing.
- Think like an attacker and like bad luck: `..`, links at every level,
  different upper and lower case, accents, spaces and newlines in names,
  look-alike folders ("target" full of photos), read-only folders, folders
  swapped between scan and clean, hostile or damaged settings.
- Repeat things. Sweep the same folder many times, with new files in between, into
  folders that already exist or are spelled differently, and undo each step.
- Keep one end-to-end test that fills a fake home with precious files, scans it,
  cleans everything offered, and checks that every precious file is unchanged.
- Each test covers one promise and is named after it.

**When you find a bug:** write the failing test first, then the smallest fix in
the app. Never weaken a test or a check to get a pass.

**Prove the tests work:** for each check in `clean()`, remove it in a scratch
copy and confirm that at least one test fails. If none does, a test is missing.

**Finish with:** the promises covered, the bugs found and fixed, the checks you
removed and which test caught each one, and anything you could not test.
