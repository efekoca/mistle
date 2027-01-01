# 9. Kiri is drawn live from the model

1 January 2027, replaces [6](0006-rendered-cat.md)

**The problem.** Every pose was a picture of one size. Once Kiri could be made larger, the pictures had to be magnified and went soft. Pictures for twice the size would have been four times as large, and the four coats already took 269 MB of an app of 449 MB.

**The decision.** The model ships after all. The rig still works out every movement ahead of time, but it packs the numbers of each frame instead of its picture. One file has the mesh, the four coats and 8,769 frames. Whenever the pose or the size changes, the agent draws the cat once into a texture of its own, and the overlay shows that picture as before.

- The texture has twice the pixels of the screen each way. Kiri's edges are as smooth at 200% as at 80%.
- Two passes: the shadow map of the key light, then the cat with four samples a pixel.
- One shader in WGSL and one list of what to draw in which order. Metal, Direct3D 11 and Vulkan only carry it out.
- A test draws 24 poses on every system and compares them with those of the Mac. They may differ by 1.5 levels of 255 on average.
- A machine without a graphics card draws on its processor. It gets a second list of triangles over the same points, one in five of them, one sample a pixel and a plain texture filter. Whiskers too thin for one sample are left out.

**The numbers.**

| | Pictures | Live |
|---|---|---|
| Kiri's files | 269 MB | 11 MB |
| The Mac app, with the smaller wallpapers | 449 MB | 97 MB |
| A new pose, CPU | | 20 to 23 µs |
| A new pose, GPU, at 2 to 8 pixels a point | | 0.53 to 0.71 ms |

Without a graphics card, a new pose at 2 pixels a point, on GitHub's machines with four processors. The Linux ones had an AMD EPYC 9V45. An older EPYC 7763 took two to three times as long.

| | As a graphics card draws it | With the lighter list |
|---|---|---|
| Debian 12 | 76 to 88 ms | 9 to 12 ms |
| Ubuntu 24.04 | 43 to 44 ms | 7 to 8 ms |
| Ubuntu 26.04 | 172 to 176 ms | 6 ms |
| Windows | 46 to 64 ms | 8 to 12 ms |

The live picture differs from the old one by 0.65 to 0.73 levels on average. The Windows pictures differ from the Mac's by 0.20 to 0.29, the Linux ones by 0.08 to 0.24.

**The cost.**

- The GPU works for each new pose, where it used to copy a picture. While the pose stays the same, nothing is drawn.
- Three renderers have a depth buffer, multisampling and a shadow map for the cat alone.
- Windows was compared on a software renderer only, Linux on one and on an Apple graphics card. Others may round differently.
- A new movement still means running the rig. The file is still too large for Git, so a source build has no cat until you make it.
