# Kiri's rig

Kiri is a real 3D model, but Mistle doesn't render one on your desktop. This folder poses the model, renders every frame ahead of time in Chrome and packs the frames into one file per coat. The app only decodes and draws them, which is how a furry cat fits into a few milliseconds.

## Render the frames the app uses

You need Node 22 or later and Chrome. Outside macOS, point `CHROME` at the browser's executable.

```sh
npm ci
npm run build:desktop -- ../../assets/art/cat-3d
```

That writes `ginger.mcat`, `grey.mcat`, `black.mcat` and `white.mcat`. Each holds 93 sequences and 6,362 frames, and is about 45 to 55 MB. `MISTLE_COAT=ginger` renders just one. The app looks for these files in `assets/art/cat-3d`, or wherever `MISTLE_CAT_CAPTURES` points.

A frame is more than a picture. It also carries the mask that snow settles on, where each paw touches the ground and which pixels count as the cat when you click.

## Check a change

```sh
npm run test:desktop
```

This measures the poses a quarter of a frame apart: bone lengths, paws that must not slide, how close the face gets to the snowball, how fast the ball leaves the paw. Then it unpacks every coat and checks all the frames again. From the repository root, `cargo test -p platform-mac cat` draws the packed frames with Metal.

Numbers don't tell you whether a movement looks like a cat, so film it too and watch it at a quarter speed. Most tests on the Metal side can record what they draw. Set one of these to a new file path and you get raw 640 × 360 BGRA at 30 frames a second:

| Variable | Test | What it shows |
|---|---|---|
| `MISTLE_DROP_BGRA` | `desktop::drops` | Picking Kiri up and letting go from different heights |
| `MISTLE_LIFE_BGRA` | `desktop::life` | Washing, scratching, preening, watching |
| `MISTLE_PLAY_BGRA` | `production_snowball` | Playing with a snowball; choose the scene with `MISTLE_PLAY_SHOT` |
| `MISTLE_TURN_BGRA` | `scheduled_turns` | Turning around while standing and sitting |
| `MISTLE_REACTIONS_BGRA` | `held_reactions` | Small reactions in every coat |

## Find your way around

- `kitten.js`, `shape.js`, `fluff.js` and `coats.js` build the body, the fur and the four coats.
- The `desktop-*.js` files hold the movements the app uses. `desktop-pack.mjs` renders and packs them.
- The `.html` pages are the studies each movement started from. Their labels are in Turkish. `npm run build:hug`, for example, builds the one where Kiri learned to hold a snowball.
