# 6. Kiri is rendered ahead of time

21 December 2026, memory on 22 December 2026

**The problem.** Kiri has fur, a scarf and more than twenty things to do, and shares the 50 ms/s with the snow. An earlier flat version swapped between drawings, and every change of angle looked like a new drawing.

**The decision.** Kiri is a 3D model that never ships. A rig in JavaScript draws every pose ahead of time, 6,372 frames for each of the four coats, and packs one file per coat. The agent picks a frame and draws it like any other sprite. It knows where the paws are in each frame, so they stay where they land and leave prints.

**The numbers.** At first the agent read the file of the chosen coat into memory. Mapping it instead gave the same pixels:

| | Memory | Instructions per frame |
|---|---|---|
| Read into memory | 130 to 153 MB | 1.01 million |
| Mapped | 78 MB | 0.95 million |

CPU time stayed the same within the noise.

**The cost.**

- The four files are 187 MB, more than half of the download. We tried lossless ways to shrink them, and the best would have saved about 14%.
- They're too big for Git, so a source build has no cat until you render the frames.
- A new movement means rendering again. Kiri can't do anything we didn't draw.
