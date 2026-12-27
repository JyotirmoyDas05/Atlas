# Repository Agent & Contributor Instructions

These rules apply to **every AI assistant, model, chat session, and human contributor** working in the Atlas repository.

## Primary Mandatory Rule: Engineering Bug Journal (`JOURNAL.md`)

`JOURNAL.md` is the shared cross-platform engineering memory for Atlas (Windows & Linux). **Every AI agent and contributor MUST follow this rule:**

1. **Read `JOURNAL.md` before debugging or porting:** Before investigating a bug, porting a feature between Windows and Linux, or modifying sensitive subsystems (`rust-glass`, DirectComposition / Wayland blur, `WH_KEYBOARD_LL` / WM hotkeys, clipboard, file indexer, native dialogs), check `JOURNAL.md` first so you reuse proven fixes and avoid repeating documented dead ends.
2. **Cross-mark platform parity when fixing an existing bug:** If you hit and fix an already-journaled bug on another OS (e.g., Linux or Windows), update that `BUG-NNN` entry's `Platform Status` (`[x] Windows` / `[x] Linux`) with the date (`YYYY-MM-DD`) and a concise platform-specific fix note + file paths.
3. **Log every newly discovered & verified bug sequentially:** Whenever a new bug is found and verified fixed, append a new sequential `BUG-NNN` entry at the bottom of `JOURNAL.md` (with date, area, platform status, symptom, root cause, pitfalls to avoid, verified fix, and key files) before committing.

## Mandatory Habit: Update Progress Map & Docs on Every Commit / PR

Before creating any commit or opening/updating any Pull Request:

1. **Update `docs/progress.json` and regenerate artifacts:**
   - Update feature statuses (`"done"`, `"in_progress"`, `"planned"`), `note`, and `path` fields in `docs/progress.json` whenever a capability is started, progressed, completed, added, or removed.
   - Run `python tools/progress.py` to regenerate:
     - `docs/progress-dark.svg`
     - `docs/progress-light.svg`
     - `docs/progress.html`
     - the `PROGRESS_SUMMARY` block inside `README.md`
   - Never hand-edit the generated SVGs, `docs/progress.html`, or the block between `<!-- PROGRESS_SUMMARY:START -->` and `<!-- PROGRESS_SUMMARY:END -->` in `README.md`.
2. **Update other affected documentation:**
   - Keep **Architecture & Stack**, **Keyboard Shortcuts**, and **Building & Running** in `README.md` accurate whenever shortcuts, crates, runtime dependencies, or platform behaviors change.
   - Update `THIRD_PARTY_NOTICES.md` if any third-party crate or vendored code with attribution requirements is added or modified.

## Verification Before Committing

Run and ensure zero warnings/failures before finalizing changes:

```powershell
python tools/progress.py --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --lib
```
