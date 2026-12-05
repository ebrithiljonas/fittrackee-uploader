# Local FitTrackee test instance

A throwaway FitTrackee 1.4.0b2 instance for development and integration tests. It needs Docker
with the Compose plugin. It only listens on `127.0.0.1:5055` (override with `FTU_TEST_PORT`),
uses fixed dummy secrets and must never be exposed or used for real data.

```sh
cargo xtask testenv up               # start, then create the user, OAuth app and equipment
cargo xtask testenv approve '<url>'  # answer the OAuth consent screen for an authorization URL
cargo xtask testenv reset            # delete the test user's workouts
cargo xtask testenv down [--volumes] # stop, optionally deleting all data
```

Web UI login: `uploader@example.test` / `uploader-test-password`.

The OAuth client id and secret are written to `.state/credentials.json` (not committed).

## Live integration tests

They are ignored by default and delete the workouts of the test user. With the instance running
(one command at a time, they share the redirect port):

```sh
cargo test -p ftu-core --test live -- --ignored --test-threads=1
cargo test -p ftu-gui --test live -- --ignored      # the whole application; may use your keyring
```
