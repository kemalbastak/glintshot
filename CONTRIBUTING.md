# Contributing

## Set up

Follow "Build and run on macOS" in `README.md`. Every terminal that runs `cargo` or `pnpm tauri` needs the
two environment lines at the top of that section.

## Workflow

1. Work on a branch and keep each change small and focused.
2. Write the test first. Every geometry, filename, settings, annotation and placement function has tests
   in the same change as the code.
3. Run the checks below before you open a pull request. CI runs the same ones.
4. Do not add comments or docstrings to code or tests. Use a clearer name or a smaller function instead.
5. Do not swallow errors. A failure is returned, logged with its identifier, or shown to the user.

Checks, from the project root:

```sh
pnpm build
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo deny check
cargo audit
pnpm lint
pnpm typecheck
pnpm test
pnpm test:canvas
pnpm i18n:check
pnpm check:arch
pnpm check:docs
pnpm check:pins
pnpm check:licenses
pnpm check:secrets
```

`cargo deny` and `cargo audit` are installed once with `cargo install cargo-deny cargo-audit --locked`.
`pnpm check:licenses` needs the crates in the cargo cache: run `cargo fetch --locked` first. Before a
release, `pnpm release:check` checks the release files. `pnpm test:canvas` needs
`pnpm exec playwright install webkit` once. The tests marked ignored in `glintshot-platform` need the
Screen Recording permission and are run by hand.

To type-check the Windows code on a Mac, run `pnpm build` and then:

```sh
PATH="/opt/homebrew/opt/llvm/bin:$PATH" LIBSQLITE3_SYS_USE_PKG_CONFIG=1 SQLITE3_LIB_DIR=/nonexistent \
  cargo check --workspace --locked --target x86_64-pc-windows-msvc
```

The two variables skip the C code of SQLite, which needs Windows headers that a Mac does not have. The
Homebrew LLVM provides `llvm-rc` for the resource step of the app. The target `x86_64-pc-windows-msvc` must be
installed. Spike S15 in `docs/performance.md` has the details.

## Commits

Use Conventional Commits: `type(scope): short summary`, in the present tense, for example
`fix(overlay): close the colour popover on escape`. The types in use are `feat`, `fix`, `docs`, `test` and
`chore`.

## Translations

The texts live in two files, one per language: `src/locales/en.json` and `src/locales/tr.json`. The
English file is the reference.

1. Add the key to `src/locales/en.json` and use it in the code (`t('group.key')` in the pages, or
   `translator.t("group.key")` in Rust).
2. Add the same key to `src/locales/tr.json`.
3. If Rust needs the key (the tray menu, for example), add it to `RUST_KEYS` in `src-tauri/src/i18n.rs`.
4. Run `pnpm i18n:check`. It fails on a key that is used but missing from `en.json`, and on a key that
   `tr.json` lacks.

To add a language, copy `en.json`, translate every value, and ask in the pull request how it should be
offered in the language list.

## Dependencies

Dependabot proposes updates once a week for Cargo, npm and GitHub Actions. TypeScript stays on the
`~6.0.3` line because `typescript-eslint` does not support a newer one yet. Do not add an HTTP client
crate: only the updater may use the network, and `cargo deny` and `tests/config/manifests.test.ts`
both check this. The private update key is never committed: `pnpm check:secrets` fails on one in the tree.
