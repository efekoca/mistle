import { find } from '../lib/dom';
import { clamp } from '../lib/math';

export const startMenuBar = (): void => {
    const bar = find('.menu-bar');
    const hero = find('.hero');
    const page = document.documentElement;
    let lastY = window.scrollY;
    let turnedAt = lastY;

    const update = (): void => {
        const y = clamp(window.scrollY, 0, page.scrollHeight - window.innerHeight);
        const goesDown = y > lastY;
        if (goesDown !== lastY > turnedAt) turnedAt = lastY;
        const isInUse = bar.querySelector(':focus-visible') !== null;
        if (goesDown && y > 120 && !isInUse) bar.classList.add('is-away');
        else if (turnedAt - y > 24 || y < 60) bar.classList.remove('is-away');
        bar.classList.toggle('is-solid', y > hero.offsetHeight - 160);
        lastY = y;
    };

    window.addEventListener('scroll', update, { passive: true });
    bar.addEventListener('focusin', () => bar.classList.remove('is-away'));
    update();
};
