import { find } from '../lib/dom';

// Opened from a folder, an address without a file name would show the folder's contents.
export const startLanguage = (): void => {
    if (window.location.protocol === 'file:') {
        find<HTMLAnchorElement>('.language').href += 'index.html';
    }
};
