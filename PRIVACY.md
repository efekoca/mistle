# Privacy

Mistle has no account, no advertising and no analytics. The app collects nothing about you.

## What it looks at

To know where snow should land, Mistle looks at where each window is, how big it is and which app it belongs to. It never looks at titles or at what is inside, and it never records your screen.

It follows the pointer so that you can brush snow away, and it notices when you drag a window so that the snow goes with it. It knows how long ago you last used the mouse or the keyboard, which keeps the cat calm while you work. It doesn't read what you type. While Hide Everything Else is on, it listens for Esc and nothing else.

It checks which app is in front so that it can pause for games and full-screen apps. On Windows, it can also go through the names of the running programs to see whether Steam started that app. It checks the battery and the time of day, and on the Mac whether the computer runs hot.

When Mistle starts, it looks up the name of your account and of your home folder. It needs them to find its own files and to leave both out of crash reports.

On the Mac, Dock Support is optional and needs the Accessibility permission. macOS asks for it only when you turn Dock Support on. Mistle uses it to find the Dock, to see when a window is minimized and to put away menu bar apps while Hide Everything Else is on. It uses it for nothing else.

With Kiri's Purr on, Mistle asks the system whether an app uses a microphone, so that the cat goes quiet during calls. Mistle never listens to the microphone and saves nothing from this check.

None of this leaves your computer. Mistle keeps only what the next part lists.

## What it saves

Mistle saves your settings, your snowmen and decorations, the memory of your latest snowman and the one you keep, when Hesper last came by, where your previous wallpaper is and any crash reports. While Hide Everything Else is on, it also notes which icons and bars it put away, on the Mac which apps, and on Linux which windows by number, so that it can bring them back after a crash. All of it stays on your computer. Crash reports leave out your user name, and nobody sees one unless you send it yourself.

You can look at these files and delete them at any time. On the Mac they are in the folder `Mistle` in `~/Library/Application Support`, and on Linux in `~/.config/mistle`. On Windows they are removed together with Mistle.

## What goes over the internet

- **On Windows**, Mistle sends nothing. New versions come through the Microsoft Store. The settings window uses Microsoft WebView2, which comes from Microsoft and follows the privacy settings of Windows.
- **On the Mac**, Mistle asks getmistle.app once a day whether there is a new version. The answer and the update itself come from GitHub. The question says which version of Mistle you have. As with any website, both also see your IP address and the language of your Mac. The log of getmistle.app keeps the address for a while. You can turn the question off under Updates in the General tab.
- **On Linux**, Mistle asks the same question once a day, through the curl or wget that came with your system, and you turn it off in the same place. If a software store or your distribution packed your copy, it doesn't ask. The settings window uses your system's Qt WebEngine.

If you get Mistle from the Microsoft Store, Microsoft shows us how many people installed it and may pass on crash data that Windows collects. The [Microsoft Privacy Statement](https://privacy.microsoft.com/privacystatement) covers that.

## Questions

Please [open an issue](https://github.com/efekoca/mistle/issues). For a security problem, use the [private form](SECURITY.md) instead. Every earlier version of this page is in its history on GitHub.
