import { findAll } from './lib/dom';
import { reducedMotion, reloadOnMotionChange, watchScreenDensity } from './lib/environment';
import { headlineFontOrTimeout } from './lib/fonts';
import { startBrowserColors } from './page/browser-colors';
import { startDownloads } from './page/downloads';
import { guardAgainstDragging } from './page/drag-guard';
import { startCoats } from './page/kiri/coat';
import { startLiveKiri } from './page/kiri/live';
import { startMenuBar } from './page/menu-bar';
import { MovableWindow } from './page/movable-window';
import { measureOptionLists, startOptionLists } from './page/options';
import { startSnowball } from './page/snowball';
import { startWallpapers } from './page/wallpapers';
import { startWeatherSettings } from './page/weather-settings';
import { measureSnow, pileOn, startSnow } from './snow';
import { startWipe } from './wipe';

const startWindows = (): void => {
    findAll('.window').forEach((element, index) => {
        const legend = element.querySelector('legend');
        const name = legend ? `${legend.textContent}, in a window` : `Window ${index}`;
        new MovableWindow(element, pileOn(element), name);
    });
};

startMenuBar();
startDownloads();
guardAgainstDragging();
startOptionLists();
startCoats();
startWeatherSettings();
startSnowball();
startWallpapers();
startWipe();
startLiveKiri();
startBrowserColors();
watchScreenDensity();
reloadOnMotionChange();

void headlineFontOrTimeout().then(() => {
    startSnow();
    if (!reducedMotion) startWindows();
    measureOptionLists();
    document.fonts.addEventListener('loadingdone', () => {
        measureSnow();
        measureOptionLists();
    });
});
