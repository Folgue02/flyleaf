# Flyleaf

Books of pages you can write, draw and sketch on, alone or together. A desktop
app for Windows, macOS and Linux. Shared books go straight from one computer to
the other, with no account.

## Install

Download it from [Releases](https://github.com/Folgue02/flyleaf/releases).

- **Windows:** run `Flyleaf-<version>-setup.exe`.
- **macOS:** open `Flyleaf-<version>.dmg` and drag Flyleaf to Applications. The
  app is not notarized, so allow it the first time in System Settings >
  Privacy & Security.
- **Linux:** unpack `flyleaf-<version>-linux-x86_64.tar.gz` and run
  `./install.sh`. Use `./install.sh --uninstall` to remove it.

## Build

Needs [Rust](https://rustup.rs) and, on Linux, the ALSA development files.

```sh
cargo run --release
```

The scripts that make the installers are in `packaging/`.

## Branches and releases

The project follows gitflow: `main` holds released versions, `develop` the work
for the next one, and features go in `feature/*`.

To release version 1.2.0:

1. `git flow release start 1.2.0`
2. Set `version = "1.2.0"` in `Cargo.toml`, run `cargo check` to update
   `Cargo.lock`, and commit both.
3. `git flow release publish 1.2.0`. GitHub builds the installers as a trial.
4. `git flow release finish 1.2.0`
5. `git push origin main develop v1.2.0`. The tag makes GitHub build the
   installers again and publish them as a release.

## License

[Flyleaf License 1.0](LICENSE). The page font, Patrick Hand, is under the
[SIL Open Font License](assets/fonts/patrick-hand/OFL.txt).
