import { findAll } from '../lib/dom';

const LATEST = 'https://github.com/efekoca/mistle/releases/latest';

const isMac = (): boolean => navigator.platform.startsWith('Mac') && !navigator.maxTouchPoints;

export const startDownloads = (): void => {
    if (!isMac()) return;
    for (const link of findAll<HTMLAnchorElement>(`[href="${LATEST}"]`)) {
        link.href = `${LATEST}/download/Mistle.dmg`;
    }
};
