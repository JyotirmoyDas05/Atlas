## Summary

<!-- Describe what this PR changes and why. -->

## Raycast Port Progress Update

- [ ] Updated `docs/progress.json` and ran `python tools/progress.py` to regenerate `docs/progress-dark.svg`, `docs/progress-light.svg`, `docs/progress.html`, and the `README.md` summary (or verified no tracked feature status changed).
- [ ] Updated `README.md` shortcuts / architecture docs and `THIRD_PARTY_NOTICES.md` if applicable.

## Verification

- [ ] `python tools/progress.py --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace --lib`
