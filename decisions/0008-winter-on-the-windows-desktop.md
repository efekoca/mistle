# 8. One picture for the whole Windows desktop

27 December 2026

**The problem.** The winter wallpaper went up monitor by monitor on a PC. Windows forgets such pictures or hands them on when a monitor is unplugged or the user goes to another virtual desktop. Winter vanished, winter stayed after it was turned off, or the user's own picture was gone.

**What Windows does.** Measured on builds 26100 and 20348, with up to three virtual displays.

- There is one picture for all monitors, and a monitor can have its own on top. A new picture for all makes Windows forget every other one, even those of monitors that are away.
- Once no connected monitor has its own picture, the others are forgotten too. If the main monitor leaves with its own, the rest can stay black.
- Windows 11 keeps the picture for all by virtual desktop. A picture for one monitor empties that memory. The next visit fills it with the picture of the desktop the user came from.
- A virtual desktop has a lasting ID only after there was a second one. Until then Explorer makes up a new ID at every start.
- A solid colour is one switch for all virtual desktops. A picture picked on any of them ends it everywhere.
- The picture for all has its new name after 2 ms, the monitors about 0.3 s later. Until then Windows also goes on speaking of a colour that is already covered, and asking for the colour again does nothing.
- A picture stays up after its file is deleted, until another one covers it. Only every second connection still gets its name.

**The decision.**

- Winter goes up as the picture for all, in the shape of the main monitor. A monitor of another shape gets its own frame only while there is one virtual desktop.
- Everything Windows has is read in one go. One function without any calls decides, and a few lines write. If a second reading right before the first write differs, it starts over.
- Winter belongs to the virtual desktop where it was turned on.
- The user's pictures are saved by virtual desktop and monitor ID before the first write. A solid colour is saved once for all desktops. It comes back once, unless the user has picked a picture since.
- Winter never covers a picture whose file is gone.
- A look nobody asked for acts only on what it saw twice, half a second apart. A command acts at once.
- On the way back the picture for all goes first and the others follow. Both are written even if their names look right.

**The cost.**

- With two or more virtual desktops, a second monitor of another shape shows a cropped frame.
- A slideshow or Windows Spotlight comes back as a still picture.
- Mirrored displays couldn't be tried. The virtual ones refuse to mirror.
