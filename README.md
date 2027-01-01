<img src=".github/media/icon.svg" width="80" alt="">

# Mistle

Mistle brings weather to your desktop. Snow falls over everything you have open, piles up on your windows and on the Dock or the taskbar, and slides off when you pull a window away. A cat called Kiri lives up there too.

It's free, it needs no account and it never asks to record your screen.

**[Download for Mac](https://github.com/efekoca/mistle/releases/latest/download/Mistle.dmg)** &emsp; **[Download for Windows](https://apps.microsoft.com/detail/9NFV7KSD8BFF)** &emsp; **[Download for Linux (beta)](#get-it)** &emsp; [Website](https://getmistle.app) &emsp; [What's new](CHANGELOG.md) &emsp; [Türkçe](README.tr.md)

![Snow on two windows and the Dock, where Kiri and a snowman sit next to a decorated tree](.github/media/desktop.webp)

## What it does

- **Snow with somewhere to land.** It collects on window tops, the Dock or the taskbar, and the bottom of the screen. Sweep it with the pointer, or call the little plow.
- **Weather that changes by itself.** Let snow and wind come and go, or stop the falling snow and keep the rest.
- **Snow you can work under.** It fades in front of your windows, so text stays easy to read. A slider sets how much of it shows.
- **Things to build.** Roll a snowball and it grows. Stack two or three for a snowman. Drop either from high up and it falls apart.
- **A tree to decorate.** Twelve ornaments, a star, gift boxes and a string of lights that can twinkle, fade or chase down the branches.
- **A visitor.** Now and then Hesper walks by with a lantern and stops to pet the cat.
- **A minute to yourself.** Hide Everything Else leaves only the wallpaper and the snow. Press Esc and your windows are back where they were.
- **Postcards.** Save a picture or a short clip of your scene. Your windows are never in it.

Clicks go straight through the snow to the app underneath. Mistle stops drawing in full screen and in Mission Control, uses fewer flakes on battery, and follows Reduce Motion.

## Kiri

Kiri is a 3D cat who walks along your windows and the Dock or the taskbar, naps, plays with snowballs and shakes the snow off. When the plow comes, Kiri runs up a tree or a window nearby and watches it go by. You can pick Kiri up, choose one of four coats and change the name. Put out a gift box and Kiri naps in it. Turn on the purr and you hear a real cat while you pet Kiri.

![Kiri in ginger, black, white and gray](.github/media/kiri.webp)

## Wallpapers

Four winter scenes follow the time of day and never stand still. Clouds, mist and chimney smoke drift by day. After dark come northern lights, a lighthouse and flickering lanterns.

![The four wallpapers side by side, from dawn to night](.github/media/wallpapers.webp)

## Get it

**Mac.** You need macOS 14 or later, on Apple silicon or Intel. [Download Mistle.dmg](https://github.com/efekoca/mistle/releases/latest/download/Mistle.dmg), open it and drag Mistle to Applications. When there's a new version, Mistle tells you and installs it once you say yes.

**Windows.** You need Windows 11, or Windows 10 version 2004 or later, on an Intel, AMD or ARM processor. [Get Mistle from the Microsoft Store](https://apps.microsoft.com/detail/9NFV7KSD8BFF). The Store installs new versions for you.

**Linux, in beta.** You need GNOME 43 or later, or KDE Plasma 6.3 or later, in its Wayland session. On Debian 12, Ubuntu 24.04 and their later versions, get the .deb for [Intel and AMD](https://github.com/efekoca/mistle/releases/latest/download/mistle_amd64.deb) or [ARM](https://github.com/efekoca/mistle/releases/latest/download/mistle_arm64.deb). It also installs what the settings window needs. On other systems, download the AppImage for [Intel and AMD](https://github.com/efekoca/mistle/releases/latest/download/Mistle-x86_64.AppImage) or [ARM](https://github.com/efekoca/mistle/releases/latest/download/Mistle-aarch64.AppImage), allow it to run and open it. If a package is missing, Mistle tells you which one to install. On GNOME, Mistle adds a small GNOME Shell extension of its own and asks you to log out once. From the next login on, it snows. Mistle tells you about new versions. The AppImage also installs them for you and downloads only what changed. So far the Linux version has only been tested in virtual machines, and computers with an NVIDIA card are the least tested. If something goes wrong on yours, please [tell us](https://github.com/efekoca/mistle/issues/new/choose).

Mistle speaks English and Turkish. Choose the language in Settings, under General.

If you ever want to remove Mistle, open the General tab in Settings first and choose Prepare to Remove Mistle, or Prepare to Uninstall on Windows and Linux. That puts your own wallpaper back before the app goes.

## How it's built

There are two processes and no game engine.

- **The agent** is written in Rust. It draws the overlay, tracks windows, runs the simulation and owns the settings.
- **Home** is the settings window, in SwiftUI on the Mac, WebView2 on Windows and Qt WebEngine on Linux. It works like a remote control. It sends the agent one JSON object per line and never changes a setting itself.

The snow is simulated and drawn on the GPU, with Metal on the Mac, Direct3D 11 on Windows and Vulkan on Linux, from the same WGSL shaders. Behavior lives in two shared crates that know nothing about any platform, so a snowball weighs the same on all of them. The compiler keeps unsafe code out of them and a test keeps them free of system libraries.

| Folder | What's in it |
|:---|:---|
| [`crates/effects-core`](crates/effects-core) | snow, objects, the cat's mind, settings and the protocol |
| [`crates/effects-render`](crates/effects-render) | what each frame contains, and how deep the snow lies |
| [`crates/platform-mac`](crates/platform-mac) | AppKit, Metal and window tracking |
| [`crates/platform-win`](crates/platform-win) | Win32, Direct3D 11 and DirectComposition |
| [`crates/platform-linux`](crates/platform-linux) | Wayland, Vulkan, KWin's window positions and the GNOME extension |
| [`crates/agent`](crates/agent) | the program that puts them together |
| [`crates/home-win`](crates/home-win) | Home for Windows |
| [`crates/home-linux`](crates/home-linux) | the same page in a Linux window |
| [`apps/home`](apps/home) | Home for the Mac |
| [`shaders`](shaders) | WGSL, compiled to Metal, HLSL and SPIR-V at build time |
| [`tools/cat-rig`](tools/cat-rig) | the 3D rig where Kiri's body and movements are made |
| [`site`](site) | the website, [getmistle.app](https://getmistle.app) |

Being quiet is a feature, so it has a budget. In our reference scene (one Retina display at 60 Hz, 3,000 flakes, 30 frames a second) the agent may use at most 50 ms of CPU time per second. We last measured 42 to 48 ms with Kiri on screen. A paused display does no GPU work at all.

[ARCHITECTURE.md](ARCHITECTURE.md) follows a frame from start to finish and names the tests worth reading. [decisions](decisions) has the reasons behind the big choices, with the numbers we measured.

## Build it

You need Rust (the version comes from `rust-toolchain.toml`) and, for the Mac app, Xcode with its Metal toolchain.

```sh
cargo run -p agent           # just the overlay and the menu
cargo test --workspace       # draws scenes off screen and checks the pixels
scripts/bundle.sh            # the whole app, in target/bundle/Mistle.app
```

Kiri's file isn't in Git, so a source build runs without the cat until you build it, which takes less than a minute. [CONTRIBUTING.md](CONTRIBUTING.md) explains how, along with everything else you need before you send a change.

## Privacy

Mistle reads where your windows are, not what's in them. It doesn't collect anything. On the Mac and Linux, the only thing it ever asks the internet is whether there's a new version, once a day, and you can turn that off. On Windows it asks nothing, because new versions come through the Store. [PRIVACY.md](PRIVACY.md) has the details.

Found a security problem? Please [report it privately](SECURITY.md).

## License

The code is free software under the [GNU GPL v3](LICENSE). You can use it, change it and share it, and whatever you share stays open under the same terms.

The name, the icon, Kiri, Hesper and the rest of the art aren't part of that. Build and run Mistle with them as much as you like, but an app of your own needs its own. The [art license](assets/LICENSE.md) says what's fine and what to ask about.
