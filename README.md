# FitTrackee Uploader

A desktop application to upload your workout files to [FitTrackee](https://docs.fittrackee.org/), for
**FitTrackee 1.4.0b2 and newer**.

Point it at a folder, for example your watch once it is connected. It lists the workouts, shows the
track and the key numbers, and uploads the original file with the sport, equipment, title and notes
you choose.

![The main window](images/main_window.png "The main window with sample data")

## Features

- FIT, GPX and TCX with preview; KML, KMZ and ZIP archives are uploaded as they are
- Recordings without GPS (treadmill, trainer) are added as workouts without a file
- Sport suggested from the file, default equipment, title suggestions from earlier uploads
- Remembers what was uploaded or skipped; can move uploaded files elsewhere and rename them
- Sign in with email and password; remembering the password is your choice
- Light and dark theme, keyboard driven
- A single executable for Linux and Windows, plus a command line tool, `ftu`

## Install

Download the archive for your system from the
[releases page](https://github.com/ebrithiljonas/fittrackee-uploader/releases) and unpack it. Run
`fittrackee-uploader` (`fittrackee-uploader.exe` on Windows).

On Linux, to add it to your application launcher:

```sh
install -Dm755 fittrackee-uploader ~/.local/bin/fittrackee-uploader
install -Dm644 fittrackee-uploader.desktop ~/.local/share/applications/fittrackee-uploader.desktop
install -Dm644 icon.png ~/.local/share/icons/hicolor/256x256/apps/fittrackee-uploader.png
```

Or build it yourself with a current stable [Rust](https://rustup.rs/) toolchain:

```sh
cargo build --release
# target/release/fittrackee-uploader and target/release/ftu
```

## Connecting to your instance

Start the application and enter the address of your instance, your email address and your password.

The uploader signs in the way FitTrackee's own web interface does, so it has **full access to your
account** while signed in. FitTrackee does not offer this login to third party applications
officially; a future release could change it.

### Your password

- With **Remember password** ticked, it is stored and the application signs in by itself.
- Without it, the password is not stored. You are asked for it on every start, and again if the
  session ends, for example after the computer slept for a while.

A remembered password goes into the system keyring: the Windows Credential Manager, or on Linux a
Secret Service provider such as GNOME Keyring or KWallet. On a system without one you can opt in to
keeping it in a file only your user can read. That file is **not encrypted**.

Over plain `http` anyone on the network can read your password.

## Using it

Choose the folder with your workouts in the settings. Then, for each file, check the sport and press
**Upload**, or **Skip** it.

| Key | Action |
|---|---|
| `Enter` | Upload (`Ctrl+Enter` while typing) |
| `S` | Skip |
| `↑` `↓` | Previous / next file |
| `Ctrl+R` | Read the folder again |
| `Ctrl+,` | Settings |

Files you uploaded or skipped earlier are hidden; **Show earlier files** brings them back.
Files are recognised by their content, so a copy or a renamed file is not uploaded twice.

If an upload was only partly imported, or its result was never seen (a lost connection, for
instance), the file is marked as needing a check. Look at FitTrackee, then choose **Done** or
**Upload again**.

FitTrackee limits the size of uploads (by default 1 MB per file and 10 files per ZIP archive). Your
administrator can raise these limits.

## Command line

`ftu` shares the settings, connection and upload history with the application.

```sh
ftu login --instance fit.example.org --email me@example.org --remember-password
ftu scan ~/watch/Activity                               # what is new?
ftu upload ~/watch/Activity --dry-run                   # what would happen?
ftu upload ride.fit --sport "Cycling (Sport)" --title "Sunday ride"
ftu --help
```

## Files

| | Linux | Windows |
|---|---|---|
| Settings | `~/.config/fittrackee-uploader/config.toml` | `%APPDATA%\fittrackee-uploader\config\` |
| Upload history, window state | `~/.local/share/fittrackee-uploader/` | `%APPDATA%\fittrackee-uploader\data\` |
| Map tile cache | `~/.cache/fittrackee-uploader/` | `%LOCALAPPDATA%\fittrackee-uploader\cache\` |

Setting `FTU_CONFIG_DIR` keeps settings, history and cache in a folder of your choice.

## Development

```sh
cargo run -p ftu-gui
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

| Crate | Content |
|---|---|
| `crates/ftu-core` | API client, sign in, file parsing, queue, upload logic |
| `crates/ftu-gui` | The desktop application (egui) |
| `crates/ftu-cli` | The `ftu` command line tool |
| `xtask` | Test instance, test fixtures, icon |

Integration tests run against a throwaway FitTrackee in Docker, see
[`testing/fittrackee/`](testing/fittrackee/).

## GitHub workflows

| Workflow | Runs on | What it does |
|---|---|---|
| [`ci.yml`](.github/workflows/ci.yml) | pushes to `main`, pull requests against `main` | checks formatting, lints and runs the tests on Linux; after a merge to `main` it also compiles on Windows |
| [`release.yml`](.github/workflows/release.yml) | pushing a tag starting with `v` | runs the CI checks, tests on Windows too, builds both binaries on Linux and Windows, packs them with checksums, and creates a **draft** release |

Linux jobs run on Ubuntu 24.04, which is also what the released Linux binary is built on. The tests
that need a FitTrackee instance are skipped there. Pull requests can only be merged into
`main` once the check **CI passed** succeeds, which needs a branch ruleset requiring it
(_Settings → Rules → Rulesets_).

To run them, the repository needs:

- GitHub Actions enabled (_Settings → Actions → General_), allowing the third party actions
  `dtolnay/rust-toolchain` and `Swatinem/rust-cache`
- an up to date, committed `Cargo.lock`, as the builds use `--locked`

No secrets have to be set up. The release job asks for permission to write releases itself.

To make a release, set the version in `Cargo.toml`, commit, then push a matching tag:

```sh
git tag -a v2.0.0 -m "FitTrackee Uploader 2.0.0"
git push origin v2.0.0
```

Check the draft on the releases page and publish it.

## Map data

The preview map shows tiles from [OpenStreetMap](https://www.openstreetmap.org/copyright) unless you
configure another server. Its [tile usage policy](https://operations.osmfoundation.org/policies/tiles/)
applies.

## License

MIT, see [`LICENSE`](LICENSE).

The embedded fonts [Inter](https://github.com/rsms/inter) and
[JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) are licensed under the SIL Open Font
License. Dependencies keep their own licenses.
