# Architecture

Mistle draws on top of everything you have open, all day. Two rules follow from that, and most of the design follows from the rules: it has to cost almost nothing, and it must never get in the way.

This page shows how the parts fit. The [decisions](decisions) folder has the reasons, with the numbers we measured at the time.

```mermaid
flowchart LR
  subgraph home["Home, only while it's open"]
    ui["Settings window<br/>SwiftUI or WebView2"]
  end
  subgraph agent["The agent, always running"]
    main["Main thread<br/>menu, settings, input"]
    poll["Window poller"]
    render["Render thread"]
    scene["Shared scene<br/>effects-core, effects-render"]
  end
  gpu["GPU<br/>flakes and piles"]
  os["Compositor"]
  ui <-->|"JSON lines"| main
  main --> scene
  poll -->|"window frames"| scene
  render --> scene
  render -->|"one submission a frame"| gpu
  gpu -->|"a finished surface"| os
```

## Two processes

The agent is a Rust binary and owns the settings. Home is a separate app that you open to change something and close again, and its memory goes with it. They talk over a Unix socket on the Mac and Linux and a named pipe on Windows, one JSON object per line.

Home keeps no copy of its own. It sends a command, the agent applies it and sends back the whole state. A setting is sent as its new value and never as a toggle, so a second copy of the command stores the same thing. It may still ask the system again, and actions such as making a snowball happen every time. [`protocol.jsonl`](crates/effects-core/protocol.jsonl) holds an example of every line, and the Rust, Swift and Windows tests all read that same file.

## Two languages

Mistle speaks English, or Turkish if you choose it in the settings. The English texts stay in the code, where you read them in place, and go through `tr`. Their Turkish is in one file, [`tr.json`](crates/effects-core/src/tr.json), which the agent, the Mac's Home and the Windows and Linux page all share. The page says some things differently on Linux, and the Turkish for those is in [`home-linux`](crates/home-linux/src/tr.json).

The agent owns the choice like any other setting and writes its messages in that language. Names that travel in the protocol, such as those of the winds, stay English, and Home translates them when it shows them. [`words.rs`](crates/effects-core/tests/words.rs) reads the sources and fails when a text has no Turkish or a Turkish text is no longer used.

## Crates

```
effects-core      objects, the cat's mind, settings, the protocol
     ▲
effects-render    flakes, piles, what each frame contains
     ▲
platform-mac      AppKit, Metal, window tracking
platform-win      Win32, Direct3D 11, DirectComposition
platform-linux    Wayland, Vulkan, KWin's window positions
     ▲
agent             picks the platform and starts it

home-win          Home for Windows, uses effects-core only
home-linux        the same page in a Linux window, uses home-win and effects-core
apps/home         Home for the Mac, in Swift
```

Behavior goes in the two shared crates. If a snowball needs to weigh something, it weighs the same on both systems because there's only one place to write it down. The shared crates also contain no unsafe code and depend on no system library, not even `libc`.

We don't rely on reviewers to notice when that slips. The compiler refuses unsafe code in `effects-core`, `effects-render` and `agent`, and [`architecture.rs`](crates/effects-core/tests/architecture.rs) reads the resolved dependency graph and fails when an arrow points the wrong way. A new crate is covered from its first build.

## A frame

On the Mac, each display has its own display link on one render thread:

1. The link fires at vsync. A paused display returns here and does nothing else.
2. The thread waits for a fixed moment after vsync. Committing right at vsync races the compositor, and some frames land early or late.
3. It picks a free surface from a ring of three. If the compositor still holds all of them, this frame is skipped. Nothing waits.
4. It takes the newest window positions, moves the objects and Kiri, and fills in the parameters for the GPU.
5. Compute passes move the flakes, let them land and settle the piles. Render passes draw the result. All of it goes to the GPU in one submission. A wallpaper with moving parts adds a second, smaller one, and a flock of geese a third while it crosses the sky.
6. The surface becomes the contents of a plain layer.

Windows follows the same order with a DirectComposition swap chain. The shaders are written once, in [WGSL](shaders), and the build turns them into Metal and HLSL.

## Snow

The flakes live on the GPU, and the CPU never sees them. A display has sixteen places where snow can lie: its bottom edge, the Dock and fourteen windows. Each one is a row of up to 1,024 columns. A flake that crosses the top of a column adds its area to it with an atomic add, so thousands can land at once without a lock.

The CPU gets back only what the rules need, such as the highest point of each pile and how much snow you scooped up.

## Windows

Mistle reads where windows are, and that needs no permission. On the Mac, a thread polls the window list ten times a second and does less when nothing has changed. While you hold the mouse button on a window, that window is followed about sixty times a second, because it may be about to move. Windows tells Mistle when a window moves.

There's a single overlay above the app windows and the Dock. Whatever should be behind a window, a far flake or the pile on another window, is masked by its rectangle. On the Mac, the menu bar, menus and popovers lie above the overlay, so they cover the snow by themselves. Panels that float lower, such as a player's controls, are masked like windows, but no snow settles on them.

The overlay never takes a click. Objects you can grab use one small separate panel that follows the pointer.

## When it stops

Full screen, Mission Control, Show Desktop, sleep, a running game, critical heat and the Pause button all stop a display. A stopped display takes no surface and submits nothing to the GPU. On the Mac, the window list is still read twice a second in full screen, because that's how Mistle notices that it is over. If you paused it yourself, that stops too. Snow continues from where it was.

On battery there are half as many flakes. Reduce Motion calms the wind, the large flakes and the lights.

## The budget

- **Scene:** one Retina display at 60 Hz, 3,000 flakes (the Moderate setting), 30 frames a second, nobody touching anything
- **Limit:** 50 ms of CPU time per second, over all cores
- **Measured:** 42 to 48 ms with Kiri on screen, 80 to 100 MB of memory (M2 Pro, macOS 27.0.1, 23 December 2026)

An earlier run came out at 69 ms while the Mac was busy with something else, so this is a budget for our code and not a promise about your machine. We have no numbers from an M1 or an Intel Mac yet.

`agent --density 2 --measure 60 180` repeats the measurement. There are no timing checks in CI, because shared runners are too noisy to trust. The tests there check causes instead: a paused display submits nothing, and a frame submits once.

## Kiri

Kiri is a 3D model. The [rig](tools/cat-rig) works out every movement ahead of time and packs the model, the coats and the numbers of each frame into one file. Whenever the pose or the size changes, the GPU draws the cat into a picture of its own, sharp at any size, and the screen shows that picture like any other. Between two poses there is nothing to draw.

What is drawn for a pose, and in what order, is one list for all systems, [`paint.rs`](crates/effects-render/src/cat/model/paint.rs). Each system only turns it into calls of its own graphics library. A test draws the same 24 poses everywhere and holds them against the Mac's.

The file isn't in Git. Tests that need it say `SKIP` when it's missing, and fail if `MISTLE_REQUIRE_CAT=1` is set. The release script sets it.

## Where to start reading

If you have ten minutes, read these three tests:

- [`crates/effects-render/tests/random_desktop.rs`](crates/effects-render/tests/random_desktop.rs): windows, the Dock, snowballs and settings change at random for thousands of frames, and no snow may appear from nowhere or go missing.
- [`crates/platform-mac/src/render/visitor_pass/submissions.rs`](crates/platform-mac/src/render/visitor_pass/submissions.rs): a paused display gives the GPU nothing to do, and a frame submits once however much is on the desktop.
- [`crates/effects-render/src/lib.rs`](crates/effects-render/src/lib.rs), `layouts_match_the_shader`: the Rust structs and the WGSL ones have the same bytes in the same places.

Tests with `still` in the name draw a whole scene without a window, check its pixels and leave the picture in `target/stills`.

## What still needs work

- `crates/platform-win/src/app.rs` is more than 8,000 lines and does too many jobs.
- `effects-core/src/objects.rs` and `effects-render/src/lib.rs` should be split as well.
- The Windows version has had far less time on real machines than the Mac one.
