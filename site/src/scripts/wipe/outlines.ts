import data from './outlines.json';

interface Line {
    start: number;
    steps: string;
}

export interface Button {
    x: number;
    y: number;
    halfWidth: number;
    halfHeight: number;
}

export interface CapOutline {
    left: number;
    top: number[];
    rim: number[];
    button: Button;
}

const NO_STEP = '<'.charCodeAt(0);

const decode = ({ start, steps }: Line): number[] => {
    const heights = [start];
    for (let i = 0; i < steps.length; i++) {
        heights.push(heights[i] + (steps.charCodeAt(i) - NO_STEP) / 2);
    }
    return heights;
};

const smoothed = (line: number[]): number[] =>
    line
        .slice(2, -2)
        .map(
            (height, i) =>
                (line[i] + 2 * line[i + 1] + 3 * height + 2 * line[i + 3] + line[i + 4]) / 9,
        );

export const FIRST = data.firstColumn;
export const roofLine = decode(data.roof);
export const footLine = decode(data.foot);

export const capOutlines: CapOutline[] = data.caps.map(({ left, top, rim, button }) => ({
    left: left + 4,
    top: smoothed(decode(top)),
    rim: smoothed(decode(rim)),
    button,
}));
