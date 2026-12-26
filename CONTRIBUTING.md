# Contributing to Stoa

Stoa is the open porch for public science. The code is licensed under the GNU Affero General Public License, version 3 or any later version (`AGPL-3.0-or-later`). The full text is `LICENSE`.

## What we welcome

Fixes, tests, documentation, and features that help researchers publish, review, and fund work in public. Use broad language: researchers, field studies, computational models, clinical trials, and grassroots discovery.

## Setup

- Node.js 22 or newer, and pnpm (the version in `package.json`). Do not use npm or yarn to install dependencies.
- Git read access to `Stoa-Science/stoa-shared` while that repository is private.
- Rust stable, 1.84 or newer, with the `clippy` component and `sccache` on `PATH` (or `RUSTC_WRAPPER=""` when running Cargo locally without `sccache`).

```sh
pnpm install
cp apps/desktop/.env.example apps/desktop/.env
```

Leave secrets empty in git. Copy real values into untracked env files only.

## Checks

```sh
pnpm check
pnpm lint
pnpm test:unit
pnpm audit --audit-level moderate
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Desktop publishing and OAuth flows stay in local or staging test mode. Do not point development configs at mainnet, and do not put secrets in the repo.

## Commits

Use a conventional commit subject: `feat:`, `fix:`, `docs:`, `test:`, `refactor:`, or `chore:`.

Keep pull requests focused. Do not commit `.env` files, service role keys, ORCID or OSF client secrets, Stripe keys, Tauri updater or code-signing keys, or access tokens.

## Security

Report vulnerabilities in private. See `SECURITY.md`. Do not open a public issue for a security bug.
