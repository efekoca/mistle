# 7. The overlay lies just above the Dock

24 December 2026

**The problem.** [Record 4](0004-one-overlay.md) put the overlay above everything and hid snow only behind app windows. When a media player's controls floated over a window, the pile on that window was drawn across them. The same went for menus, popovers and every small window.

**The numbers.** Levels of windows on the Mac, from back to front:

| | Level |
|---|---|
| App windows | 0 |
| Floating panels | 1 to 19, mostly 3 |
| The Dock | 20 |
| The overlay | 21, was 102 |
| The menu bar | 24 |
| Popovers and menus | 25 to 101 |

**The decision.**

- The overlay lies one level above the Dock. What macOS puts higher covers the snow without any work from us.
- Panels below it are in the window list we already read. They hide the snow behind them like an app window, but catch none.
- Every window gets a rectangle, however small. There's room for 32 on a display. When there are more, the ones with a pile come first, then the ones in front.
- Windows has no such levels. A panel there is a topmost window with the tool or the no-activate style.

**The cost.**

- No window list says which windows are see-through. One that covers almost a whole screen is taken for a helper and hides nothing. A smaller one hides the snow behind it, even if it's empty.
- On Windows, a panel with its own transparency per pixel can't be told from an empty one. Snow still crosses those.
- Notifications on the Mac are at level 21 as well, and within a level the last to come up is in front. One that's already there when the overlay returns from a pause can have snow across it.
