import { findAll } from '../lib/dom';

const LATEST = 'https://github.com/efekoca/mistle/releases/latest';

const linux = (): string | undefined =>
    /X11;.* Linux (x86_64|aarch64)/.exec(navigator.userAgent)?.[1];

/** The name of the visitor's system and the file for it. */
const here = (): [string, string] | undefined => {
    if (navigator.platform.startsWith('Mac') && !navigator.maxTouchPoints) {
        return ['Mac', 'Mistle.dmg'];
    }
    const machine = linux();
    return machine ? ['Linux', `Mistle-${machine}.AppImage`] : undefined;
};

export const startDownloads = (): void => {
    const found = here();
    if (!found) return;
    const [system, file] = found;
    for (const link of findAll<HTMLAnchorElement>(`[href="${LATEST}"]`)) {
        link.href = `${LATEST}/download/${file}`;
    }
    for (const name of findAll('[data-system]')) name.textContent = system;
};
