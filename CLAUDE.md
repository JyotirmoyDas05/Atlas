# Claude / AI Instructions for Atlas

Follow all instructions in [AGENTS.md](AGENTS.md).

## Primary Mandatory Rule: Engineering Bug Journal (`JOURNAL.md`)

- **Before debugging or porting across Windows/Linux**, read [JOURNAL.md](JOURNAL.md) to avoid repeating known pitfalls and to reuse proven cross-platform fixes.
- **When fixing an existing journaled bug on another OS**, cross-mark its `Platform Status` (`Windows` / `Linux`) with the date and platform-specific fix note.
- **When fixing any new bug**, append a new sequential `BUG-NNN` entry to [JOURNAL.md](JOURNAL.md) with date, symptom, root cause, pitfalls, verified fix, and key files before committing.

## Non-Negotiable Rule for Every Commit & PR

On **every** commit and Pull Request:
- Update `docs/progress.json` whenever a Raycast feature changes status, then run `python tools/progress.py` to regenerate `docs/progress-dark.svg`, `docs/progress-light.svg`, `docs/progress.html`, and the `README.md` progress block.
- Keep shortcuts, architecture notes, and `THIRD_PARTY_NOTICES.md` in sync with code changes.
- Verify `python tools/progress.py --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace --lib` pass before committing.
