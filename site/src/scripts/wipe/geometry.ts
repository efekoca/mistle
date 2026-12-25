import { clamp, smoothstep } from '../lib/math';

export const PICTURE_WIDTH = 2400;
export const COLUMN = 2;
export const COLUMNS = PICTURE_WIDTH / COLUMN;

export type Area = [left: number, top: number, right: number, bottom: number];

export const join = (a: Area | null, b: Area | null): Area | null => {
    if (!a || !b) return a ?? b;
    return [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[2], b[2]), Math.max(a[3], b[3])];
};

export const ease = (t: number): number => smoothstep(0, 1, t);

export const sample = (values: ArrayLike<number>, position: number): number => {
    const index = clamp(Math.floor(position), 0, values.length - 1);
    const next = Math.min(values.length - 1, index + 1);
    const share = clamp(position - index, 0, 1);
    return values[index] * (1 - share) + values[next] * share;
};

export interface Size {
    width: number;
    height: number;
    scale: number;
}
