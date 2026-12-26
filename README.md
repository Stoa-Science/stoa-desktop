# Stoa desktop

The desktop workspace for [Stoa](https://stoa.science), the open porch for public science. `apps/desktop` is a Tauri v2 app. Save draft and Publish revision store the snapshot through the Rust revision engine in `crates/stoa-vcs-engine`. `crates/stoa-parser` parses manuscripts statically.

License: GNU AGPLv3 or later. See `LICENSE`.

The shared packages `@stoa/types` and `@stoa/ui` come from Stoa-Science/stoa-shared as git dependencies pinned to a tag.

## Requirements

- Node.js 22 or newer, and pnpm 12
- Rust 1.84 or newer with `sccache` on `PATH` (the workspace sets `rustc-wrapper`)
- On Linux: `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `patchelf`


`@stoa/ui` depends on `@stoa/types` with `workspace:*`, which only resolves inside stoa-shared. So `pnpm-workspace.yaml` here overrides `@stoa/types` to the same git tag and sets `blockExoticSubdeps: false`, because pnpm otherwise rejects a git dependency that arrives as a subdependency. The override points only at Stoa-Science/stoa-shared, pinned to `v0.1.0`.

## First run

```sh
pnpm install
cp apps/desktop/.env.example apps/desktop/.env
pnpm --filter @stoa/desktop tauri dev
```

## Checks

```sh
pnpm --filter @stoa/desktop check
pnpm --filter @stoa/desktop lint
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

`cargo test --workspace` includes a generated dataset of about 50 MB. The bytes are created in the test and are not stored in git.

## Security

Report vulnerabilities in private. See `SECURITY.md`.
