# Repository Agent & Contributor Instructions

These rules apply to **every AI assistant, model, chat session, and human contributor** working in the Atlas repository.

## Mandatory Habit: Update Documentation & Raycast Port Progress on Every Commit / PR

Before creating any commit or opening/updating any Pull Request:

1. **Update `README.md` → `## Raycast Port Progress`:**
   - Update the 10×5 square graph (`🟩` Complete, `🟨` In Progress, `⬜` Planned) whenever a feature is started, progressed, completed, or removed.
   - Update the matching row(s) in the **Detailed Feature Breakdown** table (status icon + concise notes).
   - Recalculate the category counts (`X / 10`) and the **Overall Parity** percentage (`(complete * 1.0 + in_progress * 0.5) / total * 100`, rounded to the nearest whole percent, plus the exact `complete · in progress · planned` counts).
   - If a commit adds a major new Raycast-parity capability not yet listed, add it to the grid/table and keep the total count & percentage consistent.
2. **Update other affected documentation:**
   - Keep **Architecture & Stack**, **Keyboard Shortcuts**, and **Building & Running** in `README.md` accurate whenever shortcuts, crates, runtime dependencies, or platform behaviors change.
   - Update `THIRD_PARTY_NOTICES.md` if any third-party crate or vendored code with attribution requirements is added or modified.

## Verification Before Committing

Run and ensure zero warnings/failures before finalizing changes:

```powershell
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --lib
```
