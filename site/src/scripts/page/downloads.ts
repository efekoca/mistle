import { find, findAll } from '../lib/dom';

const RELEASE = 'https://github.com/efekoca/mistle/releases/latest';
const DMG = `${RELEASE}/download/Mistle.dmg`;
const STORE = 'https://apps.microsoft.com/detail/9NFV7KSD8BFF';

const { platform, maxTouchPoints } = navigator;
const isMac = platform.startsWith('Mac') && !maxTouchPoints;
const isWindows = platform.startsWith('Win');

// The page is written with the Mac first. Each button changes over to the other system.
const putWindowsFirst = (): void => {
    document.documentElement.dataset.system = 'windows';
    for (const system of findAll('a .system')) {
        const wasMac = system.textContent === 'Mac';
        system.textContent = wasMac ? 'Windows' : 'Mac';
        system.closest('a')!.href = wasMac ? STORE : RELEASE;
    }
};

export const startDownloads = (): void => {
    if (!isMac && !isWindows) return;
    if (isWindows) putWindowsFirst();
    else for (const link of findAll<HTMLAnchorElement>(`[href="${RELEASE}"]`)) link.href = DMG;
    find<HTMLAnchorElement>('.menu-download').href = isMac ? DMG : STORE;
};
