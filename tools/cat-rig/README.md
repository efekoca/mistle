# Kiri's rig

This is where Kiri's body, coats and movements are made. The tool poses the model in headless Chrome, measures every frame and packs all of it into one file, `kiri.mcat`. The app draws the cat from that file with [`kiri.wgsl`](../../shaders/kiri.wgsl) and needs nothing else from here.

You need Node 22 or later and Chrome. If Chrome isn't in its usual place on a Mac, set `CHROME` to its path.

```sh
npm ci
npm run build:desktop -- ../../assets/art/cat-3d
```

That takes less than a minute and writes about 11 MB for all four coats.

## Tests

```sh
npm test                                             # the poses, without Chrome
npm run test:frames -- ../../assets/art/cat-3d       # the file you built
node tests/desktop-visibility.mjs                    # what the camera sees, with Chrome
```

The first one is where most mistakes show up. It walks through the movements and checks that bones keep their length, planted paws stay where they are, nothing sinks into the floor and every movement starts where the one before it ended. Adding `--subframes` to a suite also checks the poses between two frames.

## Where things are

| Files | What they hold |
|:---|:---|
| `model.js`, `kitten.js`, `shape.js`, `fluff.js`, `coats.js` | the body, the fur and the four coats |
| `motion.js`, `walk.js`, `play.js`, `*-pose.js` | single movements |
| `desktop.js`, `desktop-*.js`, `life.js`, `life-*.js` | the tracks the app plays, built from those movements |
| `desktop-model.js`, `desktop-outline.js`, `desktop-thin.mjs`, `desktop-pack.mjs`, `desktop-codec.mjs` | measuring and packing |

## The file format

`kiri.mcat` starts with the eight bytes `MCAT3D21`. Sections follow, each with its packed size, its full size and a zlib stream. All numbers are little-endian.

1. The 130 tracks, in a fixed order: a 12-byte name and the number of frames. There are 8,769 frames in total.
2. 37 floats for each frame. They say where the paws are and how much weight each one carries, where the head, the chest and the hips are, how far the frame has travelled, where the snowball sits and where the fur meets the floor.
3. Where the cat is solid, in points, and where each row of pixels begins and ends. Clicks and snow need that without a picture.
4. The numbers that move the model: every bone, the eyes, the whiskers, the paws and the light. Each is a 16-bit share of the largest value it ever has. The bath, the scratching and the snowflake have some of their own.
5. The skeleton, the 47 parts, their points and triangles, and the other shapes that parts bend into. Each part has a second list of triangles, about one in five of the first, for a machine that draws without a graphics card.
6. The colours of the four coats, and two sheets of pigment for each.

After the sections comes one picture for each frame that says where snow may lie on the fur, at 224 × 144 pixels. Those are Huffman coded, either on their own or as the difference from one other frame in the same block of 256 frames within the track. That way the app never has to unpack more than two to show one.

`desktop-pack.mjs` and `desktop-codec.mjs` write the format, and [`frames.rs`](../../crates/effects-render/src/cat/frames.rs) and [`model.rs`](../../crates/effects-render/src/cat/model.rs) read it. If you change one side, change the other and the signature.
