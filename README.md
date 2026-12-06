# FitTrackee Uploader

A desktop application to upload your workout files to [FitTrackee](https://docs.fittrackee.org/), for
**FitTrackee 1.4.0 and newer**.

Point it at a folder, for example your watch once it is connected. It lists the workouts, shows the
track and the key numbers, and uploads the original file with the sport, equipment, title and notes
you choose.

![The main window](images/main_window.png "The main window with sample data")

## Features

- FIT, GPX and TCX with preview; KML, KMZ and ZIP archives are uploaded as they are
- Recordings without GPS (treadmill, trainer) are added as workouts without a file
- Sport suggested from the file, default equipment, title suggestions from earlier uploads
- Remembers what was uploaded or skipped; can move uploaded files elsewhere and rename them
- Signs in with OAuth 2.0: the application never sees your password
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

FitTrackee asks every user to register third party applications themselves. You only do this once.

1. Start the application and enter the address of your instance.
2. Choose **Open registration page** (or go to _Account → Apps → Add a new application_ on your
   instance) and create an app with any name and:
   - Redirect URL: `http://127.0.0.1:8765/callback`
   - Scopes: `profile:read`, `workouts:read`, `workouts:write`, `equipments:read`
3. Copy the **client ID** and **client secret** FitTrackee shows into the application.
4. Choose **Connect in the browser**, sign in there and allow access.

The authorization lasts as long as you use the application at least every 20 days; after that you
are asked to allow access again.

If port 8765 is taken on your computer, change it in the settings and use the same port in the
redirect URL of the app.

### Where the secrets go

The client secret and the tokens are stored in the system keyring: the Windows Credential Manager, or
on Linux a Secret Service provider such as GNOME Keyring or KWallet. On a system without one you can
opt in to keeping them in a file only your user can read. That file is **not encrypted**.

Use `https` for your instance. Over plain `http` anyone on the network can read the tokens.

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
ftu login --instance fit.example.org --client-id <ID>   # asks for the client secret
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

## Upgrading from the Python version

Version 2 is a complete rewrite and does not read the old settings: connect again and choose your
folders. The old `config.json` contains a login token, so delete it.

## Development

```sh
cargo run -p ftu-gui
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

| Crate | Content |
|---|---|
| `crates/ftu-core` | API client, OAuth, file parsing, queue, upload logic |
| `crates/ftu-gui` | The desktop application (egui) |
| `crates/ftu-cli` | The `ftu` command line tool |
| `xtask` | Test instance, test fixtures, icon |

Integration tests run against a throwaway FitTrackee in Docker, see
[`testing/fittrackee/`](testing/fittrackee/).

## Map data

The preview map shows tiles from [OpenStreetMap](https://www.openstreetmap.org/copyright) unless you
configure another server. Its [tile usage policy](https://operations.osmfoundation.org/policies/tiles/)
applies.

## License

MIT, see [`LICENSE`](LICENSE). This applies from version 2.0.0 on; the earlier Python application in
the git history was published under the GNU Affero General Public License v3.0.

The embedded fonts [Inter](https://github.com/rsms/inter) and
[JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) are licensed under the SIL Open Font
License. Dependencies keep their own licenses.
