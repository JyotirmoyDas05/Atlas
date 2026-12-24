# GitHub Copilot Instructions for Atlas

Follow all instructions in `AGENTS.md`.

## Mandatory Documentation Rule
Every commit and Pull Request **must** keep the Raycast Port Progress map up to date:
- Edit `docs/progress.json` for any feature status change and run `python tools/progress.py` (which updates `docs/progress-dark.svg`, `docs/progress-light.svg`, `docs/progress.html`, and the `PROGRESS_SUMMARY` block in `README.md`).
- Update shortcuts, architecture notes, and `THIRD_PARTY_NOTICES.md` when applicable.
