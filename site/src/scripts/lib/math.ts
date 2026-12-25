export const clamp = (value: number, min: number, max: number): number =>
    value < min ? min : value > max ? max : value;

export const smoothstep = (from: number, to: number, value: number): number => {
    const t = clamp((value - from) / (to - from), 0, 1);
    return t * t * (3 - 2 * t);
};

export const randomBetween = (min: number, max: number): number =>
    min + Math.random() * (max - min);
