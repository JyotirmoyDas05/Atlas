# Claude / AI Instructions for Atlas

Follow all instructions in [AGENTS.md](AGENTS.md).

## Non-Negotiable Rule for Every Commit & PR

On **every** commit and Pull Request:
- Update `docs/progress.json` whenever a Raycast feature changes status, then run `python tools/progress.py` to regenerate `docs/progress-dark.svg`, `docs/progress-light.svg`, `docs/progress.html`, and the `README.md` progress block.
- Keep shortcuts, architecture notes, and `THIRD_PARTY_NOTICES.md` in sync with code changes.
- Verify `python tools/progress.py --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace --lib` pass before committing.
