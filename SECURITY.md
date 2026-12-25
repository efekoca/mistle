# Security

Please don't open a public issue for a security problem. Use [private vulnerability reporting](https://github.com/efekoca/mistle/security/advisories/new) instead. Tell us what you found, how to reproduce it and which version you used. You'll get an answer within a week, and credit in the release notes if you want it.

Only the latest release gets fixes.

## What's worth knowing

- **Updates.** The update feed and every update that Mistle installs itself are signed with a key that only the maintainer has, on the Mac on top of Apple's Developer ID signature. Mistle refuses anything that doesn't match, before it opens it. You install the .deb yourself; its checksum is in `SHA256SUMS` beside it.
- **The control socket.** Home talks to the agent through a Unix socket (a named pipe on Windows) that only your own user account can open.
- **Permissions.** Mistle reads window positions, never their contents. Accessibility is optional. It helps Mistle find the Dock, notice when a window is minimized and hide the panels of menu bar apps.
- **Network.** One request a day for the update feed, and none if you turn update checks off.

A way around any of these is exactly the kind of report we'd like to get.
