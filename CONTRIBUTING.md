# Helping out

Thank you! You do not need to be a programmer to help.

- **Tell us how your camera behaves.** Open a "My camera" issue with the model and what worked. This is the most useful thing you can do.
- **Report a problem.** In the phone app, "Share problem report" under Settings collects the log. It holds no passwords, but it can show names and addresses of your cameras, so read it before you post it.
- **Fix or add something.** For anything big, open an issue first, so nobody works for nothing.

Never post passwords, serial numbers, or pictures from your cameras.

## Where things are

| Folder | What it is |
| --- | --- |
| `core/` | Everything that talks to cameras, in Rust. No screens. Both apps use it. |
| `desktop/` | The Windows app, in Rust with egui. |
| `android/` | The phone app, in Kotlin with Jetpack Compose. |
| `mobile/` | The small bridge between the phone app and `core/`. |
| `tests/sim/` | A pretend camera and recorder, so you can work without real ones. |

A camera feature usually starts in `core/`, then gets a line in `mobile/src/lib.rs`, then a screen.

## Build the phone app

You need [Rust](https://rustup.rs) 1.101 or newer, a JDK (17 or newer) and the Android SDK with an NDK. Android Studio installs the last two.

    android/build.sh debug install

On Windows, run it in Git Bash. After the first run you can also open the `android` folder in Android Studio.

## Build the Windows app

You need Rust 1.101 or newer and MinGW-w64 (for example from [WinLibs](https://winlibs.com)) with its `bin` folder on `PATH`.

    rustup default stable-x86_64-pc-windows-gnu
    cargo build --release -p cctv-manager

Put `ffmpeg.exe` next to `target/release/cctv-manager.exe`, or set `CAMMAN_FFMPEG` to its path.

## Test

Quick tests, on any system:

    cargo test -p camcore

Everything, against the pretend cameras. Needs Windows, Python, openssl and ffmpeg:

    bash tests/run.sh C:/temp/cam C:/path/to/ffmpeg.exe

To try the phone app without a camera, start the pretend one and connect the phone by USB:

    python tests/sim/fake_camera.py cert.pem key.pem cam.h264 --http 18400 --rtsp 18401
    adb reverse tcp:18400 tcp:18400
    adb reverse tcp:18401 tcp:18401

Then choose "Type the address" with `127.0.0.1:18400`, user `admin`, password `p@ss w/rd#1`. `tests/run.sh` creates the three files.

## Adding a brand

Live video and settings use ONVIF and need nothing special. Old recordings and family logins do: every maker has its own way.

- `core/src/recordings.rs` and `core/src/family.rs` hold the CP PLUS and Dahua way. Use them as a pattern.
- Teach the pretend recorder in `tests/sim/fake_camera.py` to answer like the new brand, and add a test.
- Then update the table in `README.md`, `docs/index.html` and `Brands.kt`.

## Send a change

`main` is protected. Fork the project, make a branch, and open a pull request. The checks build both apps and run all tests by themselves; when they are green, the change can go in. For something big, open an issue first, so nobody does the same work twice.

## Rules that must stay

- **Never repeat a refused login by itself.** Cameras lock the account after a few wrong tries.
- **Never log or send a password.** Logins and video go only to the user's own cameras, and there is no server of ours.
- **Settings stay closed when the app is not on the camera's own network.** A mistake from far away can make a camera unreachable.
- **The address of the invite page stays the same for ever.** It is in every invite that was sent (`PAGE` in `core/src/invite.rs`, `docs/join`).
- Write messages in plain words that anyone can understand.

By sending a change you agree that it is shared under the [MIT license](LICENSE).
