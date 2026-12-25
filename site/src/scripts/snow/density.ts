import { screenDensity } from '../lib/environment';

export let density = screenDensity();

export const updateDensity = (): void => {
    density = screenDensity();
};
