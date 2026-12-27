# Kiri's rig

Kiri is a 3D model, but Mistle never runs one. This tool poses the model, renders every frame in headless Chrome and packs each coat into one `.mcat` file. The app only unpacks and draws those frames.

You need Node 22 or later and Chrome. If Chrome isn't in its usual place on a Mac, set `CHROME` to its path.

```sh
npm ci
npm run build:desktop -- ../../assets/art/cat-3d
```

That writes `ginger.mcat`, `grey.mcat`, `black.mcat` and `white.mcat`, around 59–71 MiB each (80 MiB maximum). The app wants all four. With one missing it leaves the cat out.

After changing a few movements you don't have to render the rest again. `MISTLE_BASE` names a folder of rendered coats to take the other tracks from, and `MISTLE_RENDER` lists the tracks to redo:

```sh
MISTLE_BASE=../../assets/art/cat-3d MISTLE_RENDER=leap,climb npm run build:desktop -- /tmp/kiri
```

## Tests

```sh
npm test                                             # the poses, without Chrome
npm run test:frames -- ../../assets/art/cat-3d       # the files you rendered
node tests/desktop-visibility.mjs                    # what the camera sees, with Chrome
```

The first one is where most mistakes show up. It walks through the movements and checks that bones keep their length, planted paws stay where they are, nothing sinks into the floor and every movement starts where the one before it ended. Adding `--subframes` to a suite also checks the poses between two frames.

## Where things are

| Files | What they hold |
|:---|:---|
| `model.js`, `kitten.js`, `shape.js`, `fluff.js`, `coats.js` | the body, the fur and the four coats |
| `motion.js`, `walk.js`, `play.js`, `*-pose.js` | single movements |
| `desktop.js`, `desktop-*.js`, `life.js`, `life-*.js` | the tracks the app plays, built from those movements |
| `desktop-pack.mjs`, `desktop-codec.mjs` | rendering and packing |

## The file format

A `.mcat` file starts with the eight bytes `MCAT3D19`. After that come 130 tracks in a fixed order, 8,769 frames in total. All numbers are little-endian.

Each track has a 12-byte name and a frame count. Each frame has 25 floats and a compressed picture. The floats say where the paws are and how much weight each one carries, where the head, the chest and the hips are, how far the frame has travelled and where the snowball sits.

A picture is 224 × 144 pixels in premultiplied Display P3. A second plane says where snow may lie on the fur. The track where Kiri holds a snowball has a third plane, so the paws can go in front of the ball. Pictures are Huffman coded, either on their own or as the difference from one other frame in the same block of 256 frames within the track. That way the app never has to unpack more than two pictures to show one.

`desktop-codec.mjs` writes the format and `crates/effects-render/src/cat/frames.rs` reads it. If you change one, change the other and the signature.
