# Contributing to Mistle

Bug reports with a short recording are as useful as code, and small fixes are welcome without asking first. For anything bigger, please open an issue before you start, so we can agree on the approach.

## Setting up

- **Mac:** Rust through [rustup](https://rustup.rs) and Xcode. If `xcrun metal` complains, run `xcodebuild -downloadComponent MetalToolchain` once.
- **Windows:** Rust and the Visual Studio C++ build tools with a Windows 11 SDK.

`cargo run -p agent` starts the overlay. `scripts/bundle.sh` builds the complete Mac app and leaves the copy in your Applications folder alone.

### Kiri's frames

The cat is rendered ahead of time. Those files are 60 to 75 MB per coat, so they're not in Git. Without them everything builds and only the cat is missing. Tests that need the frames say `SKIP` in their output. To render them yourself you need Node 22 or later and Chrome:

```sh
cd tools/cat-rig
npm ci
npm run build:desktop -- ../../assets/art/cat-3d
```

This renders all four coats, and Mistle wants all four. With one missing it leaves the cat out, and `scripts/bundle.sh` stops until the folder is complete or gone.

## Before you open a pull request

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
swift test --package-path apps/home             # if you touched Home
swift test --package-path tools/dynamic-heic    # if you touched the wallpaper packer
npm test --prefix tools/cat-rig                 # if you touched Kiri's rig, after npm ci
node --test crates/home-win/tests/*.test.mjs    # if you touched the page of Home on Windows
npm run check --prefix site                     # if you touched the website, after npm ci
```

The tests draw real frames without opening a window and save them under `target/stills`. Look at them when you change something visible.

If you work on a Mac and touch shared or Windows code, you can still type-check it:

```sh
cargo clippy -p effects-core -p effects-render -p platform-win -p agent -p home-win \
  --all-targets --target x86_64-pc-windows-msvc -- -D warnings
```

On Linux, Mistle runs in KDE Plasma's Wayland session. The settings window is built around the system's Qt WebEngine: install `qt6-webengine-dev` on Debian and Ubuntu, `qt6-qtwebengine-devel` on Fedora. The icons need `rsvg-convert`.

```sh
cargo run -p agent                              # everything but the settings and the wallpapers
cargo test -p effects-core -p effects-render -p platform-linux -p home-linux -p agent
cargo build --release -p agent -p home-linux && scripts/stage-linux.sh target/stage
target/stage/bin/mistle                         # the whole app
```

## What we care about, in order

1. **It has to be cheap.** This runs all day over someone else's work. Anything that happens every frame needs a reason, and nothing happens on a display that is paused. Measure before and after:
   `cargo build --release -p agent && target/release/agent --density 2 --measure 60 180`
2. **It has to look right.** Sharp at native resolution, with no sudden jumps. The cat moves at the speed a cat moves.
3. **It has to be ours.** Names, characters and pictures are made for Mistle. Please don't bring in anyone else's.

A few rules keep the code easy to maintain:

- Behavior goes in `effects-core` or `effects-render`, so every platform gets it. System calls and `unsafe` stay in the `platform-` and `home-` crates. [ARCHITECTURE.md](ARCHITECTURE.md) shows how the crates fit together.
- AppKit runs on the main thread, and the main thread never waits for the GPU.
- The overlay never takes a click. Objects you can drag have a small panel of their own.
- Mistle never asks for Screen Recording. Accessibility is optional, and only turning Dock Support on asks for it.
- When you add something to the protocol, add an example line to `crates/effects-core/protocol.jsonl`. The Rust and Swift tests both read it.
- Every text people see goes through `tr` and has its Turkish in `crates/effects-core/src/tr.json`. `cargo test -p effects-core --test words` names the ones that are missing. If you don't speak Turkish, say so in the pull request.
- With Reduce Motion on, no light blinks and nothing drifts or jumps.
- Comments say why, not what. Shorter code wins.

Commit messages are one plain English sentence about what changed for the person using it, such as "Keep Kiri's eyes shut through the turn while preening".

## License

Code you send is published under the [GNU GPL v3](LICENSE), like the rest of Mistle, and you agree that it ships together with Mistle's art. You keep the copyright to what you wrote. Art follows the [art license](assets/LICENSE.md), so talk to us before you draw something.

If you add or update a dependency, run `scripts/notices.py`. It writes down whose work we ship.

## Code of conduct

The [code of conduct](CODE_OF_CONDUCT.md) applies everywhere in the project.
