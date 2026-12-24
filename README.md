<p align="center"><img src="assets/art/brand/icons/winter/AppIcon.svg" width="112" alt=""></p>

# Mistle

Mistle brings weather to your desktop. Snow falls over everything you have open, piles up on your real windows and the Dock, and slides off when you pull a window away. A cat called Kiri lives up there too.

It's free, it needs no account and it never asks to record your screen.

![Snow days for your desktop: Kiri, a snowman and a decorated tree under the northern lights](.github/media/snow-days.jpg)

## What it does

- **Snow with somewhere to land.** It collects on window tops, the Dock and the bottom of the screen. Sweep it with the pointer, or call the little plow.
- **Weather that changes by itself.** Let snow and wind come and go, or stop the falling snow and keep the rest.
- **Snow you can work under.** It fades in front of your windows, so text stays easy to read. Bring it back to full there, or hide it.
- **Things to build.** Roll a snowball and it grows. Stack two or three for a snowman. Drop either from high up and it falls apart.
- **Kiri.** A 3D cat that walks along your windows and the Dock, naps, chases snowballs and shakes the snow off. You can pick Kiri up, choose one of four coats and change the name.
- **A tree to decorate.** Twelve ornaments, a star, gift boxes and a string of lights that can twinkle, fade or chase down the branches.
- **Four winter wallpapers** that follow the time of day and never stand still: drifting clouds, mist and chimney smoke, then northern lights, a lighthouse and flickering lanterns after dark.
- **Postcards.** Save a picture or a short clip of your scene. Your windows are never in it.

Clicks go straight through the snow to the app underneath. Mistle stops drawing in full screen and in Mission Control, uses fewer flakes on battery, and follows Reduce Motion.

![Kiri in ginger, black, white and gray](.github/media/kiri.webp)

![A postcard made in Mistle: a decorated tree and a snowman under the northern lights](.github/media/postcard.jpg)

## Get it

Mistle needs macOS 14 or later and runs on Apple silicon and Intel. Download the disk image from [Releases](https://github.com/efekoca/mistle/releases), open it and drag Mistle to Applications. When there's a new version, Mistle tells you and installs it once you say yes.

If you ever want to remove it, open the General tab in Settings and choose Prepare to Remove Mistle first. That puts your own wallpaper back before you delete the app.

The Windows version lives in this repository as well. It works, but it isn't ready to download yet.

## How it's built

Two processes and no game engine.

| | |
|---|---|
| **The agent** | Written in Rust. It draws the overlay, tracks windows, runs the simulation and owns every setting. |
| **Home** | The settings window, in SwiftUI. It's a remote control: it sends the agent one JSON object per line over a Unix socket and never touches a setting itself. |

The snow is simulated and drawn on the GPU with Metal on the Mac and Direct3D 11 on Windows, from the same WGSL shaders. Behavior lives in two shared crates that know nothing about either platform, so a snowball weighs the same on both. The compiler keeps unsafe code out of them and a test keeps them free of system libraries.

```
crates/effects-core    snow, objects, the cat's mind, settings, the protocol
crates/effects-render  what each frame contains, and the pile height fields
crates/platform-mac    AppKit, Metal, window tracking
crates/platform-win    Win32, Direct3D 11, DirectComposition
crates/agent           the binary that puts them together
crates/home-win        Home for Windows
apps/home              Home for the Mac
shaders                WGSL, compiled to Metal and HLSL at build time
tools/cat-rig          the rig that Kiri's frames are rendered from
```

Being quiet is a feature, so it has a budget. In our reference scene (one Retina display at 60 Hz, 3,000 flakes, 30 frames a second) the agent may use at most 50 ms of CPU time per second. We last measured 42 to 48 ms with Kiri on screen. A paused display does no GPU work at all.

[ARCHITECTURE.md](ARCHITECTURE.md) follows a frame from start to finish and names the tests worth reading. [decisions](decisions) has the reasons behind the big choices, with the numbers we measured.

## Build it

You need Rust (the version comes from `rust-toolchain.toml`) and, for the Mac app, Xcode with its Metal toolchain.

```sh
cargo run -p agent           # just the overlay and the menu
cargo test --workspace       # draws scenes off screen and checks the pixels
scripts/bundle.sh            # the whole app, in target/bundle/Mistle.app
```

Kiri's rendered frames are too large for Git, so a source build runs without the cat until you add them. [CONTRIBUTING.md](CONTRIBUTING.md) explains how, along with everything else you need before you send a change.

## Privacy

Mistle reads where your windows are, not what's in them. It doesn't collect anything. The only thing it ever asks the internet is whether there's a new version, once a day, and you can turn that off.

Found a security problem? Please [report it privately](SECURITY.md).

## License

The code is free software under the [GNU GPL v3](LICENSE). You can use it, change it and share it, and whatever you share stays open under the same terms.

The name, the icon, Kiri, Hesper and the rest of the art aren't part of that. Build and run Mistle with them as much as you like, but an app of your own needs its own. The [art license](assets/LICENSE.md) says what's fine and what to ask about.
