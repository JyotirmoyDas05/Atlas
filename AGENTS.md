# Repository Agent & Contributor Instructions

These rules apply to **every AI assistant, model, chat session, and human contributor** working in the Atlas repository.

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
