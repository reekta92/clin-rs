# Contributing to clin

Thank you for considering contributing to clin! Here's how to get started.

## Getting Started

1. Fork and clone the repository
2. Install Rust 1.90.0+ via [rustup](https://rustup.rs)
3. Build: `cargo build --locked`
4. Run against a disposable vault: `cargo run --locked -- --vault /tmp/clin-dev-vault`

## Shared backend

[clin-core](https://github.com/reekta92/clin-core) is an independent repository, not a
workspace member. A normal build fetches the Git revision in `Cargo.toml` and `Cargo.lock`.
For a paired change, clone it next to this checkout and run:

```sh
(cd ../clin-core && cargo test --locked && bash scripts/check-consumer.sh)
python3 scripts/check_upstream.py ../clin-core
scripts/check.sh clippy test msrv
```

Core CI checks Rust 1.90 and stable, rejects frontend dependencies and runs a separate
client against the extracted package. Clin CI retains the terminal idle test and executable
integration suite. Pin the reviewed core commit by full SHA, refresh the lockfile and update
the Nix hash below. Never commit a developer-local path dependency.

Rust callers can still use `clin::storage`, `clin::config` and other re-exports. Config colors
are now neutral values. Keybinding and sequence methods require the host traits
`StorageKeybinds`, `PresetBindings` or `SequenceConfig` from `clin::keybinds`.
Use `Storage::open_existing` for inspection or `Storage::initialize` with explicit support
paths and a drawing validator for interactive use instead of `Storage::init()`.

## Releasing

**Registry prerequisite:** Cargo replaces the Git source with the declared version when
packaging. Publish and verify the corresponding `clin-core` release first, switch Clin to
that registry version, remove the Git-only hash and source exception, refresh
`Cargo.lock`, and run `cargo package --locked` before releasing Clin. The development
pin alone does not make a crates.io installation possible.

Releases are fully automated via **Actions → Release → Run workflow**.

1. Select bump type: `patch`, `minor`, or `major`. Use the separate `prerelease` flag and identifier for pre-releases.
2. Click **Run workflow**

This produces:
- **Platforms:** Linux x86_64, Linux aarch64, Windows x86_64, macOS aarch64 (Apple Silicon)
- **Linux packages:** `.deb` (x86_64 + aarch64), `.rpm` (x86_64 + aarch64), AppImage (x86_64). The workflow updates PKGBUILD references for downstream AUR maintainers.
- **Other package managers:** crates.io; Nix consumes the repository flake (no separate release publish step)
- **Artifacts:** changelog, .tar.xz, .tar.gz, .zip, .dmg

### Application icons

`assets/icon.svg` is the source for the application icon, including the README logo.
After editing it, run `python3 .github/scripts/generate_icons.py` (requires
`rsvg-convert` from librsvg and Python Pillow) and commit the generated
`assets/clin.png`, `clin.ico`, and `assets/clin.icns` together.

Linux packages install the SVG and PNG into the `hicolor` icon theme, and Windows
builds embed the ICO in `clin.exe`. macOS archives and DMGs include `clin.app`,
which uses the ICNS and launches the bundled terminal executable in Terminal.
The shared release workflow in `reekta92/.github` includes these assets in release
archives so the AUR package can install the same desktop launcher and icons.

### Required repository secrets

| Secret | Source | Used by |
|---|---|---|
| `BOT_TOKEN` | Optional bot token with discussion write access | Release discussions |
| `CARGO_REGISTRY_TOKEN` | [crates.io/settings/tokens](https://crates.io/settings/tokens) — publish scope | crates.io publish |


## Development

- **Local CI runner**: `scripts/check.sh` runs formatting, Clippy, tests, dependency policy, and the declared minimum Rust check locally. CI additionally runs Windows/macOS tests and verifies the extracted registry package; `cargo package --locked` reproduces package compilation. Install stable Rust with rustfmt/Clippy, the toolchain declared by `rust-version`, cargo-deny, and Python 3.11+. Missing tools fail the check. Use `scripts/check.sh clippy test` for a subset; `scripts/check.sh check` is an optional separate stable build check.
- **Code style**: Run `cargo fmt --all` before committing
- **Linting**: Run `cargo clippy --locked --all-targets -- -D warnings` and fix all warnings
- **Testing**: Run `cargo test --locked`; ignored performance tests are opt-in
- **CI test runner**: `python3 scripts/test_ci.py` builds the tests once and runs
  the idle-view check alongside the remaining suite, including doctests. The idle
  process has a 30-second deadline; remaining tests have five minutes. Either
  failure fails CI and terminates the other process. CI uses line tables for
  dev/test debug information to reduce build and cache size.
- **Commits**: Use Conventional Commits (`docs:`, `fix:`, `feat:`, etc.); the generated changelog filters other messages. Do not hand-edit `CHANGELOG.md` or bump `Cargo.toml` for releases. The changelog is historical release data; current behavior belongs in the guides.
- **Architecture**: See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the system overview
- **Configuration reference**: See [docs/CONFIG_REFERENCE.md](docs/CONFIG_REFERENCE.md)

### Nix packaging

The flake supports `x86_64-linux`, `aarch64-linux`, and `aarch64-darwin`.
Run `nix flake check --all-systems --no-build` to evaluate every package and
development shell, then `nix flake check` to build and check the native package.
`nix develop` provides the Rust tools and the package's native dependencies.
The Nix workflow runs these checks on native Linux and macOS runners.

`nix/package.nix` vendors the committed `Cargo.lock`. When changing a Git
dependency's revision or version, update its `cargoLock.outputHashes` entry
and rebuild with Nix. Keep `flake.lock` committed; normal builds must use its
pinned nixpkgs revision. Package checks verify the installed command, version,
desktop launcher, and icons; the standard Rust CI runs the application tests.

Source overrides through `.overrideAttrs` use the replacement source's
`Cargo.lock`, including sources filtered with `lib.cleanSource` or
`lib.fileset.toSource`. Set `version` separately when targeting a different release.
If Git dependency hashes change, replace `cargoDeps` using
`rustPlatform.importCargoLock` with the replacement lockfile and hashes;
`cargoLock` is already consumed by the builder before `.overrideAttrs` runs.
Flake checks also test lockfile selection and dependency overrides.

### Checking upstream libraries

Run an existing adapter contract against a candidate library checkout:

```sh
python3 scripts/check_upstream.py ../pinstar
python3 scripts/check_upstream.py ../graf
python3 scripts/check_upstream.py ../draw-rs
```

This requires Python 3.12+ and stable Rust. The script archives the current
committed Clin revision into a temporary directory, patches the dependency's
actual registry or Git source, and resolves the candidate there. It verifies that Cargo
selected the candidate as Clin's direct dependency before running the matching
adapter or shared-vault tests with `--locked`. The original manifest and lockfile remain
untouched. Build artifacts reuse `target/`, or `CARGO_TARGET_DIR` when set.
Commit paired Clin changes before running this command; uncommitted Clin edits
are not included. Candidate library edits are read from its working tree.

Library CI uses the same command through the shared `clin-compat.yml` workflow
and pins the supported Clin commit to a full SHA. For a coordinated API change,
link the library PR and the paired Clin PR, test that committed Clin revision,
then release the compatible library and update Clin's dependency pin in a linked
PR. An incompatible candidate version fails instead of silently testing the old
dependency. See [dependency compatibility](docs/DEPENDENCY_PATCHES.md)
for the published Mermaid backend; consumers need no root Cargo patch.

Test the development tools without building Clin:

```sh
python3 -m unittest discover -s .github/scripts -p 'test_check_*.py' -v
```

## Documentation and Wiki

The [GitHub Wiki](https://github.com/reekta92/clin-rs/wiki) is generated from all root-level Markdown files and `docs/**/*.md`. Update these source files through the usual pull request process; do not edit generated wiki pages directly, because the next sync overwrites those edits. Keep session plans, implementation reports, personal paths, and run logs out of these published sources. Local scratch files and graph artifacts are not published.

`.github/workflows/wiki.yml` tests the generator on documentation pull requests and publishes after relevant changes reach `main`. Maintainers can also run **Actions → Sync Wiki → Run workflow** on `main`. New documentation files are discovered automatically; removed files are removed from the wiki. Handwritten pages outside the generated page names are preserved.

Publication uses the automatically provided `GITHUB_TOKEN` with `contents: write` permission scoped to the publish job. No additional secret is required for wiki sync. Pull request jobs retain read-only repository access.

Run the generator tests locally:

```bash
python3 -m unittest discover -s .github/scripts -p 'test_sync_wiki.py' -v
```

To preview generated pages in a separate wiki checkout without publishing:

```bash
git clone git@github.com:reekta92/clin-rs.wiki.git /tmp/clin-wiki
python3 .github/scripts/sync_wiki.py /tmp/clin-wiki --revision "$(git rev-parse HEAD)"
git -C /tmp/clin-wiki diff
```

## Pull Requests

See [the shared development process](docs/DEVELOPMENT.md) for repository roles,
workspace setup, coordinated changes and [release acceptance](docs/RELEASE_CHECKLIST.md).

1. Create a feature branch from `main`
2. Make your changes with clear, descriptive commits
3. Ensure `cargo fmt`, `cargo clippy`, and `cargo test` pass
4. Open a PR with a description of what changed and why

## Bug Reports

Open a [bug report](https://github.com/reekta92/clin-rs/issues/new) with reproduction steps, Clin version, OS, terminal, and relevant configuration. Use a disposable example vault; omit private notes and credentials.

## Feature Requests

Open a [feature request](https://github.com/reekta92/clin-rs/issues/new) describing the use case and expected behavior.

## License

By contributing, you agree that your contributions will be licensed under the [GPL-3.0 License](LICENSE).
