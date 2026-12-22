# 4. One overlay and a window mask

10 December 2026

**The problem.** Some flakes should fall behind your windows. The system can do that for us if we put a second panel below them.

**The numbers.** The full snow scene with one panel took 34 to 36 ms/s. With a second panel below the windows it took 56 to 57 ms/s and 25 to 59 MB more memory. That version simulated twice. We estimated 36 to 50 ms/s for a better one, which still left no room for anything else.

**The decision.** One panel above everything. Flakes that belong behind a window are hidden by its rectangle.

**The cost.** The mask is late while a window moves, because we read the position, draw and only then show it. We estimated 35 to 60 ms, which is 35 to 60 points in a quick drag. To hide that, the far flakes fade out around a window while you drag it and come back when it stops.

A second panel would be right only while a window moves, and we'd pay for it in every frame.
