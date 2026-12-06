# Local FitTrackee test instance

A throwaway FitTrackee instance (1.4.0b2 unless chosen otherwise) for development and integration tests. It needs Docker
with the Compose plugin. It only listens on `127.0.0.1:5055` (override with `FTU_TEST_PORT`),
uses fixed dummy secrets and must never be exposed or used for real data.

```sh
cargo xtask testenv up               # start, then create the user and equipment
cargo xtask testenv reset            # delete the test user's workouts
cargo xtask testenv down [--volumes] # stop, optionally deleting all data
```

Web UI login: `uploader@example.test` / `uploader-test-password`.

## Other versions

The oldest supported version is 1.3.8. `FTU_TEST_VERSION` names the image tag; give each version its
own port. It runs next to the default instance with separate data. Set both variables for every
command, tests included:

```sh
export FTU_TEST_VERSION=v1.3.8 FTU_TEST_PORT=5056
cargo xtask testenv up
```

## Live integration tests

They are ignored by default and delete the workouts of the test user. With the instance running
(one command at a time, they share the test user):

```sh
cargo test -p ftu-core --test live -- --ignored --test-threads=1
cargo test -p ftu-gui --test live -- --ignored      # the whole application; may use your keyring
```
