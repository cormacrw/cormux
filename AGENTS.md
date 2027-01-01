# Cormux

See `README.md` for the stack and the commands to build, lint and test.

## Releasing

`develop` and `main` are protected: open a PR against `develop` and don't push to either branch directly. Releases are automatic: every 8 hours that `develop` has changed, `.github/workflows/nightly.yml` bumps the patch version and fast-forwards `main`, and `release.yml` publishes the Mac app and, if `ios/` changed, uploads the iPhone app to TestFlight. Don't bump the version or merge `develop` into `main` by hand. For a minor or major bump, run `scripts/bump-version.sh <version>` in a PR. See the README's Releasing section.

`main` CI also runs `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`, and so does every PR, so run both (plus `pnpm lint` and `pnpm check`) before opening one.
