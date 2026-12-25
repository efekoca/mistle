import { asset } from '../../lib/assets';
import { find, findAll } from '../../lib/dom';
import { followChoices } from '../options';

export type Coat = 'ginger' | 'black' | 'white' | 'grey';

const NAMES: Record<Coat, string> = {
    ginger: 'ginger',
    black: 'black',
    white: 'white',
    grey: 'gray',
};

export const allCoats = Object.keys(NAMES) as Coat[];

const listeners: ((coat: Coat) => void)[] = [];

export const onCoatChange = (listener: (coat: Coat) => void): void => {
    listeners.push(listener);
};

export const currentCoat = (): Coat => document.documentElement.dataset.coat as Coat;

const choices = (): HTMLInputElement[] => findAll<HTMLInputElement>('.coats input');

const showChoice = (): void => {
    for (const input of choices()) input.checked = input.value === currentCoat();
};

const wear = (coat: Coat): void => {
    document.documentElement.dataset.coat = coat;
    showChoice();

    const picture = find('.live-kiri picture');
    const image = find<HTMLImageElement>('img', picture);
    find<HTMLSourceElement>('source', picture).srcset =
        `${asset(`kiri-${coat}-700.avif`)} 700w, ${asset(`kiri-${coat}-1400.avif`)} 1400w`;
    image.src = asset(`kiri-${coat}-700.webp`);
    image.alt = image.alt.replace(/a \w+ 3D/, `a ${NAMES[coat]} 3D`);
    find<HTMLImageElement>('.sleeping-kiri').src = asset(`${coat}-curl.webp`);

    for (const listener of listeners) listener(coat);
    followChoices();
};

export const startCoats = (): void => {
    for (const input of choices()) {
        input.addEventListener('change', () => wear(input.value as Coat));
    }
    window.addEventListener('pageshow', () => {
        showChoice();
        followChoices();
    });
};
