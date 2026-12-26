# Stoa desktop

The desktop workspace for [Stoa](https://stoa.science), the open porch for public science. `apps/desktop` is a Tauri v2 app. Save draft and Publish revision store the snapshot through the Rust revision engine in `crates/stoa-vcs-engine`. `crates/stoa-parser` parses manuscripts statically.

License: GNU AGPLv3 or later. See `LICENSE`.

The shared packages `@stoa/types` and `@stoa/ui` come from `Stoa-Science/stoa-shared` as git dependencies pinned to a tag. While `Stoa-Science/stoa-shared` is private, local `pnpm install` needs Git read access to that repository, and GitHub Actions requires the repository secret `STOA_SHARED_READ_TOKEN` (a fine-grained token with `Contents: read` on `Stoa-Science/stoa-shared`).

## Requirements

- Node.js 22 or newer, and pnpm 12
- Rust 1.84 or newer with `sccache` on `PATH` (the workspace sets `rustc-wrapper`; prefix Cargo commands with `RUSTC_WRAPPER=""` if `sccache` is not installed)
- On Linux: `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `patchelf`

## First run

```sh
pnpm install
cp apps/desktop/.env.example apps/desktop/.env
pnpm --filter @stoa/desktop tauri dev
```

Use the same publishable values in `apps/desktop/.env` as `apps/web/.env` in `Stoa-Science/stoa-web`.

## Checks

```sh
pnpm --filter @stoa/desktop check
pnpm --filter @stoa/desktop lint
pnpm --filter @stoa/desktop test:unit
pnpm audit --audit-level moderate
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo audit
```

`cargo test --workspace` includes a generated dataset of about 50 MB. The bytes are created in the test and are not stored in git.

## Security

Report vulnerabilities in private. See `SECURITY.md`.
