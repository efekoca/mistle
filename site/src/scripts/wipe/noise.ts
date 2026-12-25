import { ease } from './geometry';

const SIZE = 64;
const values = Array.from({ length: SIZE * SIZE }, () => Math.random() - 0.5);

export const noise = (x: number, y: number): number => {
    const column = Math.floor(x);
    const row = Math.floor(y);
    const u = ease(x - column);
    const v = ease(y - row);
    const left = column & (SIZE - 1);
    const right = (column + 1) & (SIZE - 1);
    const top = (row & (SIZE - 1)) * SIZE;
    const bottom = ((row + 1) & (SIZE - 1)) * SIZE;
    return (
        (values[top + left] * (1 - u) + values[top + right] * u) * (1 - v) +
        (values[bottom + left] * (1 - u) + values[bottom + right] * u) * v
    );
};
