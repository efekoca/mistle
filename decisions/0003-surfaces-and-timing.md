# 3. A ring of three surfaces, committed at a fixed moment

10 December 2026

**The problem.** Showing an empty transparent frame already costs something, and that cost comes back thirty times a second.

**The numbers.** Clearing a full Retina display at 30 frames a second:

| | Agent | Added to the window server |
|---|---|---|
| `CAMetalLayer` | 50 ms/s | 200 ms/s |
| `IOSurface` as the contents of a plain layer | 27 ms/s | 95 ms/s |

`CAMetalLayer` would have spent the whole budget before drawing a flake.

**The decision.**

- Three surfaces per display: one on screen, one the compositor may still be reading and one to draw into. If none is free, the frame is skipped.
- Frames are made on a separate render thread. The main thread never waits for the GPU.
- A frame is committed at a fixed moment after vsync, 3 ms at 120 Hz and 7 ms at 60 Hz. The compositor starts about half a millisecond after vsync, so a commit right at vsync sometimes arrives a refresh early or late. With the fixed delay, every interval in the recorded 60 Hz runs was 33.33 ms.
- The default is 30 frames a second. You can choose 15, 20, 30 or 60, because those divide both 60 and 120 Hz evenly.

**The cost.** Three full-size surfaces take about 71 MB on a 14-inch display.
