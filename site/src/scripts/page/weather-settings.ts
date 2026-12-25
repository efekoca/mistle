import { find } from '../lib/dom';
import { reducedMotion } from '../lib/environment';
import { setWeather, weather } from '../snow/weather';
import { followChoices } from './options';

type Setting = 'snow' | 'wind';
type Spell = Record<Setting, number> | null;

const SPELLS: Spell[] = [
    { snow: 3, wind: 1 },
    { snow: 2, wind: 2 },
    null,
    { snow: 1, wind: 0 },
    { snow: 4, wind: 3 },
    { snow: 2, wind: 1 },
    null,
    { snow: 0, wind: 0 },
    { snow: 3, wind: 2 },
];
const SPELL_LASTS = 11000;
const CLEAR_LASTS = 8000;

export const startWeatherSettings = (): void => {
    if (reducedMotion) return;
    const form = find<HTMLFormElement>('.weather-settings');
    const choice = (name: Setting) => form.elements.namedItem(name) as RadioNodeList;
    const toggle = (name: string) => form.elements.namedItem(name) as HTMLInputElement;
    const snowfall = toggle('snowfall');
    const automatic = toggle('automatic');
    let nextSpell = 0;
    let timer = 0;

    const show = ({ snow, wind }: Record<Setting, number>): void => {
        choice('snow').value = String(snow);
        choice('wind').value = String(wind);
        followChoices();
    };

    const startSpell = (): void => {
        const spell = SPELLS[nextSpell];
        nextSpell = (nextSpell + 1) % SPELLS.length;
        if (spell) show(spell);
        setWeather(spell ? { ...spell, falling: true } : { wind: 0, falling: false });
        form.classList.toggle('is-clear', !spell);
        timer = window.setTimeout(startSpell, spell ? SPELL_LASTS : CLEAR_LASTS);
    };

    const apply = (input: HTMLInputElement): void => {
        if (input === automatic && automatic.checked) {
            snowfall.checked = true;
            startSpell();
            return;
        }
        clearTimeout(timer);
        automatic.checked = false;
        form.classList.remove('is-clear');
        if (input.type === 'radio') snowfall.checked = true;
        setWeather({
            snow: Number(choice('snow').value),
            wind: Number(choice('wind').value),
            falling: snowfall.checked,
        });
    };

    form.addEventListener('change', ({ target }) => apply(target as HTMLInputElement));
    // Picking what Automatic had already picked changes nothing in the list, but it means "keep it".
    form.addEventListener('click', ({ target }) => {
        const input = target as HTMLInputElement;
        if (input.type === 'radio' && automatic.checked) apply(input);
    });
    window.addEventListener('pageshow', () => {
        if (timer) return;
        show(weather);
        snowfall.checked = weather.falling;
        automatic.checked = false;
    });
};
