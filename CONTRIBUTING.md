# Contributing to Mistle

Thanks for being here. Bug reports with a short recording are as useful as code, and small fixes are welcome without asking first. If you have something bigger in mind, open an issue before you write it so we don't both lose an evening.

## Setting up

- **Mac:** Rust through [rustup](https://rustup.rs) and Xcode. If `xcrun metal` complains, run `xcodebuild -downloadComponent MetalToolchain` once.
- **Windows:** Rust and the Visual Studio C++ build tools with a Windows 11 SDK.

`cargo run -p agent` starts the overlay. `scripts/bundle.sh` builds the complete Mac app and leaves the copy in your Applications folder alone.

### Kiri's frames

The cat is rendered ahead of time. Those files are around 45 MB per coat, so they're not in Git. Without them everything builds and all tests pass, only the cat is missing. To render them yourself you need Node 22 or later and Chrome:

```sh
cd tools/cat-rig
npm ci
npm run build:desktop -- ../../assets/art/cat-3d
```

Render all four coats together; a partial set disables the cat and breaks the tests.

## Before you open a pull request

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
swift test --package-path apps/home          # if you touched Home
```

The tests draw real frames without opening a window and save them under `target/stills`. Look at them when you change something visible.

If you work on a Mac and touch shared or Windows code, you can still type-check it:

```sh
cargo clippy -p effects-core -p effects-render -p platform-win -p agent --all-targets \
  --target x86_64-pc-windows-msvc -- -D warnings
```

## What we care about, in order

1. **It has to be cheap.** This runs all day over someone else's work. Anything that happens every frame needs a reason, and nothing happens on a display that is paused. Measure before and after:
   `cargo build --release -p agent && target/release/agent --density 2 --measure 60 180`
2. **It has to look right.** Sharp at native resolution, with no sudden jumps. The cat moves at the speed a cat moves.
3. **It has to be ours.** Names, characters and pictures are made for Mistle. Please don't bring in anyone else's.

A few rules keep the code easy to live with:

- Behaviour goes in `effects-core` or `effects-render`, so both platforms get it. System calls and `unsafe` stay in `platform-mac` and `platform-win`.
- AppKit runs on the main thread, and the main thread never waits for the GPU.
- The overlay never takes a click. Objects you can drag have a small panel of their own.
- Mistle never asks for Screen Recording. Accessibility is optional and only for the Dock.
- When you add something to the protocol, add an example line to `crates/effects-core/protocol.jsonl`. The Rust and Swift tests both read it.
- With Reduce Motion on, nothing blinks, drifts or jumps.
- Comments say why, not what. Shorter code wins.

Commit messages are one plain English sentence about what changed for the person using it, such as "Keep Kiri's eyes shut through the turn while preening".

## Licence

Code you send is published under the [GNU GPL v3](LICENSE), like the rest of Mistle, and you agree that it ships together with Mistle's art. You keep the copyright to what you wrote. Art follows the [art licence](assets/LICENSE.md), so talk to us before you draw something.

If you add or update a dependency, run `scripts/notices.py`. It writes down whose work we ship.

## Being decent

Our [code of conduct](CODE_OF_CONDUCT.md) is short, and it applies everywhere in the project.
