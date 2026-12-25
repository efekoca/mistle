import { asset } from '../../lib/assets';
import { find, findAll } from '../../lib/dom';
import { reducedMotion } from '../../lib/environment';
import { followChoices } from '../options';
import { LivingScene, type View } from './living-scene';

const DESCRIPTIONS: Record<string, string> = {
    'alpine-village': 'Alpine Village wallpaper: a village under steep snowy peaks',
    'pine-valley':
        'Pine Valley wallpaper: snowy mountains, a frozen lake and a cabin among the pines',
    'aurora-fjord': 'Aurora Fjord wallpaper: a red lighthouse by the water under snowy mountains',
    'lantern-bridge': 'Lantern Bridge wallpaper: a stone bridge with lanterns over a frozen stream',
};
const TURN_LASTS = 900;
const SHOW_WAITING_AFTER = 350;

const filesFor = ({ place, time }: View): { srcset: string; src: string } => {
    const base = asset(`places/${place}-${time}`);
    return {
        srcset: `${base}-1000.avif 1000w, ${base}-2000.avif 2000w`,
        src: `${base}-1000.webp`,
    };
};

export const startWallpapers = (): void => {
    const room = find('.wallpapers');
    const land = find('.landscape');
    const canvas = find('canvas', land);
    const form = find('.view-settings');
    const choices = findAll<HTMLInputElement>('input', form);
    let view: View = { place: 'pine-valley', time: 'dusk' };
    let wishes = 0;
    let waiting = 0;
    const scene = new LivingScene(view);

    const pictures = (): HTMLElement[] => findAll('picture', land);

    const stopWaiting = (): void => {
        clearTimeout(waiting);
        form.classList.remove('is-waiting');
    };

    const showView = (): void => {
        for (const input of choices) input.checked = input.value === view[input.name as keyof View];
        followChoices();
    };

    const pictureOf = (wanted: View): HTMLElement => {
        const { srcset, src } = filesFor(wanted);
        const picture = pictures()[0].cloneNode(true) as HTMLElement;
        const image = find<HTMLImageElement>('img', picture);
        find<HTMLSourceElement>('source', picture).srcset = srcset;
        image.removeAttribute('loading');
        image.src = src;
        image.alt = `Mistle’s ${DESCRIPTIONS[wanted.place]}`;
        picture.style.opacity = '0';
        return picture;
    };

    const turnTo = (next: HTMLElement, wish: number): void => {
        const old = pictures();
        room.dataset.time = view.time;
        land.insertBefore(next, canvas);
        land.classList.add('is-turning');
        next.getBoundingClientRect();
        next.style.opacity = '1';
        for (const picture of old) picture.style.opacity = '0';
        setTimeout(
            () => {
                for (const picture of old) picture.remove();
                if (wish === wishes) land.classList.remove('is-turning');
            },
            reducedMotion ? 0 : TURN_LASTS,
        );
    };

    const change = async (): Promise<void> => {
        const checked = (name: keyof View): string =>
            find<HTMLInputElement>(`[name=${name}]:checked`, form).value;
        const wanted = { place: checked('place'), time: checked('time') };
        const wish = ++wishes;
        clearTimeout(waiting);
        waiting = window.setTimeout(() => form.classList.add('is-waiting'), SHOW_WAITING_AFTER);

        const next = pictureOf(wanted);
        const hasLoaded = await find<HTMLImageElement>('img', next)
            .decode()
            .then(
                () => true,
                () => false,
            );
        if (wish !== wishes) return;
        stopWaiting();
        if (!hasLoaded) {
            showView();
            return;
        }
        view = wanted;
        turnTo(next, wish);
        scene.change(view);
    };

    const preload = (input: HTMLInputElement): void => {
        const shown = find<HTMLImageElement>('img', land);
        if (input.checked || !shown.currentSrc.endsWith('avif')) return;
        const image = new Image();
        image.sizes = find<HTMLSourceElement>('source', land).sizes;
        image.srcset = filesFor({ ...view, [input.name]: input.value }).srcset;
    };

    for (const input of choices) {
        input.addEventListener('change', () => void change());
        input.closest('label')?.addEventListener('pointerenter', () => preload(input));
    }
    window.addEventListener('pageshow', () => {
        if (!wishes) showView();
    });
};
