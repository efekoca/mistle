import { find, findAll } from '../lib/dom';

const RELEASE = 'https://github.com/efekoca/mistle/releases/latest';
const DMG = `${RELEASE}/download/Mistle.dmg`;
const STORE = 'https://apps.microsoft.com/detail/9NFV7KSD8BFF';

const { platform, maxTouchPoints, userAgent } = navigator;
const isMac = platform.startsWith('Mac') && !maxTouchPoints;
const isWindows = platform.startsWith('Win');
const linuxMachine = /X11;.* Linux (x86_64|aarch64)/.exec(userAgent)?.[1];

// The page is written with the Mac first. Each Mac button changes to `system`, the others to the Mac.
const putFirst = (system: string, link: string): void => {
    document.documentElement.dataset.system = system.toLowerCase();
    for (const name of findAll('a .system')) {
        const wasMac = name.textContent === 'Mac';
        name.textContent = wasMac ? system : 'Mac';
        name.closest('a')!.href = wasMac ? link : RELEASE;
    }
    find<HTMLAnchorElement>('.menu-download').href = link;
};

export const startDownloads = (): void => {
    if (isMac) {
        for (const link of findAll<HTMLAnchorElement>(`[href="${RELEASE}"]`)) link.href = DMG;
        find<HTMLAnchorElement>('.menu-download').href = DMG;
    } else if (isWindows) {
        putFirst('Windows', STORE);
    } else if (linuxMachine) {
        // It runs on one desktop only, so visitors read what it needs before the big button.
        putFirst('Linux', '#linux');
        const giant = find<HTMLAnchorElement>('.giant-button');
        giant.href = `${RELEASE}/download/Mistle-${linuxMachine}.AppImage`;
    }
};
