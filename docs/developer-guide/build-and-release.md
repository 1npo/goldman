# Build, release, and deploy

- [Release](#release)
- [CI/CD pipelines](#cicd-pipelines)
- [Artifacts and deployment](#artifacts-and-deployment)

## Release

- Work happens on `<type>/<short-kebab-description>` branches, merged to `main` with `git merge --no-ff`. There are no pull requests.
- The version lives in `[workspace.package]` in the root [Cargo.toml](../../Cargo.toml); every crate inherits it. Bump it with [cargo-edit](https://github.com/killercup/cargo-edit) (`cargo install cargo-edit --locked`) on a `chore/release-X.Y.Z` branch, commit `Bump version to X.Y.Z`, merge `--no-ff`, and push:

  ```sh
  cargo set-version --workspace --bump minor   # or major, patch; also updates Cargo.lock
  ```

- Before the push that carries the bump:
  1. Run `scripts/capped.sh scripts/ci-check.sh`. CI tests nothing until a bump, and the push hook blocks a bump push whose checks fail.
  2. If the changes touch paths, files, locks, processes, or `cfg(unix)`/`cfg(windows)` code, run `scripts/windows-check.sh clippy` and `scripts/windows-check.sh test` (once: `scripts/windows-check.sh setup`, which needs sudo).
- After the push, run `scripts/ci-watch.sh`; it exits 0 only if the run succeeded.
- The API has its own version, `API_VERSION` in `src/lib.rs`. Raise it only for a change that breaks existing clients or servers; clients refuse a server whose API version differs. `goldman --version` prints both (`goldman X.Y.Z (api v1)`).

## CI/CD pipelines

| Pipeline | Trigger | What it does |
|---|---|---|
| [`release.yaml`](../../.github/workflows/release.yaml) (Release) | every push to `main` | Reads the version. If `vX.Y.Z` has no tag: runs `integration.yaml`, builds and packages for Linux and Windows, tags, creates the GitHub Release with notes from [`release-notes.sh`](../../scripts/release-notes.sh), then runs `cargo publish`. Otherwise it stops after reading the version. |
| [`integration.yaml`](../../.github/workflows/integration.yaml) (Integration) | called by `release.yaml`; by hand (Actions, Integration, Run workflow) | `rust` job on `ubuntu-latest` and `windows-latest`: format check, clippy, and the test targets (sandbox tests are compiled, not run). `relay` job: ruff and pytest. |

- So CI runs only for a version bump. Other pushes, documentation included, run nothing but the version check.
- [`ci-check.sh`](../../scripts/ci-check.sh) runs the Linux steps of `integration.yaml` locally. Keep the two in step.
- Publishing to crates.io is skipped, with a notice, while the `CARGO_REGISTRY_TOKEN` repository secret is unset.
- The tag is pushed before the GitHub Release is created. If creating the Release fails, a rerun fails at `git tag`, and a later push treats the version as released.
- The headless build (`--no-default-features`) is first compiled during a release.

## Artifacts and deployment

- Artifacts: each OS builds headless (`--no-default-features`) and packages it, then builds with the app and packages that, since both builds write `target/release/goldman`.

  | Artifact | Holds |
  |---|---|
  | `goldman_X.Y.Z_amd64.deb` | cargo-deb, the default metadata in `crates/goldman/Cargo.toml`: `/usr/bin/goldman`, the user unit (not enabled), `deploy/goldman.desktop`, the icon (PNG and SVG in `hicolor`). `Depends` comes from the binary (`$auto`), so it lists `libwebkit2gtk-4.1-0`; the workflow fails if it doesn't. |
  | `goldman-headless_X.Y.Z_amd64.deb` | the `headless` variant: the binary and the user unit. The two packages conflict and replace each other. |
  | `goldman-X.Y.Z-linux-x86_64.tar.gz` | the binary, `LICENSE`, `README.md`, `goldman.desktop`, `goldman.png` |
  | `goldman-headless-X.Y.Z-linux-x86_64.tar.gz` | the binary, `LICENSE`, `README.md` |
  | `goldman-X.Y.Z-windows-x86_64.zip`, `goldman-headless-X.Y.Z-windows-x86_64.zip` | `goldman.exe`, `LICENSE`, `README.md` |

  The `.deb`s are built on `ubuntu-latest`, so they need its glibc (2.39) or newer. The desktop entry runs `goldman ui`; its `StartupWMClass` is `goldman`, the window's app id (GTK's program name, since Tauri's `enableGTKAppId` is off). Check a packaging change locally with `cargo deb -p goldman --no-build` after a release build, and `dpkg-deb -f`/`-c` on the result.
- `goldman.exe` is a console program, because it is the CLI too. Started from Explorer, Windows gives it a console window; `ui::console` (Windows only) frees it when goldman is the only process attached, which closes it. It is goldman's one `unsafe` code, so the workspace lint is `unsafe_code = "deny"` with an `allow` on that function, not `forbid`.
- Never create tags by hand; CI does. A build that fails leaves no tag, so fix it and push again.
- Deployment is manual: install the release on the server machine and restart `goldman-server`; the steps are in the user guide's [Running on a server](../user-guide/server.md#running-on-a-server). `deploy/goldman-server.service` is the one systemd user unit: `Type=simple`, `Restart=on-failure` after 30 s, backing off to 15 min (`RestartSteps`, `RestartMaxDelaySec`) so a locked store at boot doesn't log every 30 s; `TimeoutStopSec=2min` lets a sync finish on stop; `PASSWORD_STORE_GPG_OPTS=--pinentry-mode=error`; write access only to the data and config directories, the token store folder, and the runtime directory (the token lock). Its `ExecStart` is `/usr/bin/goldman`, where the `.deb` installs it. After editing it, run `systemd-analyze verify --user deploy/goldman-server.service`.
