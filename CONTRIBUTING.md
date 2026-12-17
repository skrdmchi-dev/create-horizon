# Contributing to Create for Horizon

Thank you for your interest in contributing to **Create for Horizon**! Community pull requests, bug reports, and feature suggestions are welcome.

## Asset Licensing Rule (Important)

Create's art assets (`assets/create/*`) are **All Rights Reserved** by The Create Team.
- **Never commit** Create textures, models, sounds, blockstates, or `.jar` files to this repository.
- Put your downloaded `create-1.21.1-6.0.10.jar` into `create-assets/` and run `python scripts/import_create_assets.py` to populate your local `assets/` directory (both are gitignored).

## How to Contribute

1. **Fork the repository** on GitHub and clone your fork locally.
2. **Import Create assets locally:**
   ```bash
   python scripts/import_create_assets.py path/to/create-1.21.1-6.0.10.jar
   ```
3. **Create a feature or fix branch** from `main`:
   ```bash
   git checkout -b feat/your-feature-name
   ```
4. **Keep 1:1 parity with Create** wherever possible:
   - Match original Create (6.0.10) behavior, math, visual proportions, particle effects, and sounds.
   - Keep core simulation logic modular under `src/engine/` with unit tests where practical.
5. **Build and test locally** with Horizon:
   ```bash
   horizon-launcher native-build . --instance create --version nightly-2026-12-20-c666da0 --trust-native-code
   ```
6. **Open a Pull Request** against `main` with a clear description of what changed and screenshots/clips for visual changes.

## Reporting Bugs & Requesting Features

- Use the GitHub issue templates under **Issues → New Issue**.
- Include your Horizon version, steps to reproduce, and screenshots/logs if available.

## Licensing

By submitting a contribution to this repository, you agree that your contributions will be licensed under the **GNU General Public License v3.0 (GPL-3.0)** — see [LICENSE](LICENSE).
