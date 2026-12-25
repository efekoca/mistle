import { find, findAll, hideFromReaders } from '../lib/dom';
import { iPhone, safari } from '../lib/environment';

const TOOLBAR_HEIGHT = 90;
const NEAR_END = 200;
const ROUNDING = 1;
const ROTATION_LASTS = 500;

const backdropOf = (element: Element): string =>
    getComputedStyle(element).getPropertyValue('--backdrop');

const createTopEdge = (): HTMLElement => {
    const edge = hideFromReaders(document.createElement('i'));
    edge.className = 'top-edge';
    document.body.append(edge);
    // Turning the phone makes Safari miss the element, until the page scrolls and it is added again.
    window.matchMedia('(orientation: portrait)').addEventListener('change', () => {
        edge.remove();
        setTimeout(() => {
            window.scrollBy({ top: -1, behavior: 'instant' });
            setTimeout(() => document.body.append(edge), 100);
        }, ROTATION_LASTS);
    });
    return edge;
};

export const startBrowserColors = (): void => {
    const page = document.documentElement;
    const menuBar = find('.menu-bar');
    const theme = find<HTMLMetaElement>('meta[name=theme-color]');
    const grounds = findAll('.section, .cost-paper, .privacy dl, footer');
    // Safari gives its toolbar the color of the page. On an iPhone that toolbar is at the bottom, and
    // the area behind the clock takes the color of a fixed element at the top of the window.
    // Other browsers show the color of the page only where it is pulled past its end.
    const topEdge = iPhone ? createTopEdge() : null;

    const groundAt = (y: number): HTMLElement =>
        grounds.findLast((ground) => ground.getBoundingClientRect().top < y + ROUNDING) ??
        grounds[0];

    const update = (isTurning: boolean): void => {
        const isMenuSolid = menuBar.matches('.is-solid:not(.is-away)');
        const above = backdropOf(isMenuSolid ? menuBar : groundAt(0));
        const below = backdropOf(groundAt(window.innerHeight + TOOLBAR_HEIGHT));
        const isNearEnd = page.getBoundingClientRect().bottom < window.innerHeight + NEAR_END;
        page.classList.toggle('is-turning', isTurning);
        page.style.backgroundColor = (safari ? iPhone : isNearEnd) ? below : above;
        if (topEdge) topEdge.style.backgroundColor = above;
        if (theme.content !== above) theme.content = above;
    };
    const follow = (): void => update(false);
    const turn = (): void => update(true);

    window.addEventListener('scroll', follow, { passive: true });
    window.addEventListener('resize', follow);
    new MutationObserver(follow).observe(menuBar, { attributeFilter: ['class'] });
    const choices = new MutationObserver(turn);
    choices.observe(page, { attributeFilter: ['data-coat'] });
    choices.observe(find('.wallpapers'), { attributeFilter: ['data-time'] });
    follow();
};
