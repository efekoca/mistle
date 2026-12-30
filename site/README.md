# getmistle.app

The front page for Mistle. Visitors get one static page: `build.ts` bundles the TypeScript modules and the styles, puts the styles into the page and gives the script and the assets hashed names. The result also opens straight from a folder.

You need Node 24 or later.

```sh
npm ci
npm run build        # writes dist/
npm run dev          # builds again on every change
npm run check        # types and formatting
npm run check-live   # compares every file on https://getmistle.app with dist/, tests its headers and links
```

`check-live` takes another address too: `npm run check-live -- https://example.com`.

## A new version of the app

The site stays as it is. The download links lead to `Mistle.dmg` in the latest release on GitHub, or to the Microsoft Store. On Linux the big button leads to the AppImage in that release, the others to what Mistle needs there. Installed copies of Mistle look for updates at `/appcast.xml`, on Linux at `/linux-update.txt`, and `public/.htaccess` sends them to the feed in the same release.

If the size of the download has changed, set `megabytes` in `release.json`, build and upload the contents of `dist/`. `npm run check-live` tells you when that is needed.

## Where things are

- `src/index.html`, `src/404.html`: the pages
- `src/tr.json`: the front page in Turkish. `translate.ts` makes `/tr/` from it, and the build stops if a sentence has no translation
- `src/styles`: one file for each section, `base.css` holds the colors and type, `turkish.css` sizes the Turkish headlines, `no-script.css` is for browsers without JavaScript
- `src/scripts/page`: menu bar, language link, browser bar colors, windows, option lists, Kiri, wallpapers, snowball
- `src/scripts/snow`: falling flakes and the snow that piles up on elements with `data-snow`
- `src/scripts/wipe`: brushing the snow off the window corner
- `src/live-kiri`: the moving Kiri, drawn in a worker. `live-kiri.ts` bundles that worker with the rig in `../tools/cat-rig`, so keep `three` at the version the rig uses
- `src/assets/scene-live.js`: the motion in the wallpapers, adapted from `../crates/home-win/ui/js/aurora-gl.js`
- `public`: copied as it is, including the server settings in `.htaccess`

## License

The code is under the [GNU GPL v3](../LICENSE), like the rest of Mistle. The pictures and Kiri follow the [art license](../assets/LICENSE.md). The typeface and three.js are other people's work, with their licenses in [`public/licenses.txt`](public/licenses.txt).
