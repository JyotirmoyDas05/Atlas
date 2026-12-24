# Claude / AI Instructions for Atlas

Follow all instructions in [AGENTS.md](AGENTS.md).

## Non-Negotiable Rule for Every Commit & PR

On **every** commit and Pull Request, update `README.md`:
- Update the **Raycast Port Progress** 10×5 square grid (`🟩` / `🟨` / `⬜`), the **Detailed Feature Breakdown** table, category totals, and the **Overall Parity** percentage.
- Keep shortcuts, architecture notes, and `THIRD_PARTY_NOTICES.md` in sync with code changes.
- Verify `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace --lib` pass before committing.
