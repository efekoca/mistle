import { context2d, createCanvas } from '../lib/dom';
import { clamp } from '../lib/math';
import { density } from './density';

export const OPEN_AIR = 1e5;
const INK = 100;
const LEDGE = 8;

export interface Frame {
    columns: number;
    rows: number;
    padX: number;
    padTop: number;
}

export interface Outline {
    ground: Float32Array;
    mask: Uint8Array | null;
}

const NOWHERE = OPEN_AIR * 10;

const emptyGround = (columns: number): Float32Array => new Float32Array(columns).fill(NOWHERE);

const baselineOf = (element: HTMLElement, before: Node): number => {
    const probe = document.createElement('i');
    probe.style.cssText = 'display:inline-block;width:0;height:0;vertical-align:baseline';
    element.insertBefore(probe, before);
    const { bottom } = probe.getBoundingClientRect();
    probe.remove();
    return bottom;
};

const drawLetters = (
    context: CanvasRenderingContext2D,
    element: HTMLElement,
    canvas: HTMLCanvasElement,
    { padX, padTop }: Frame,
): void => {
    const style = getComputedStyle(element);
    context.setTransform(density, 0, 0, density, 0, 0);
    context.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;

    const box = element.getBoundingClientRect();
    const baseline = padTop + baselineOf(element, canvas) - box.top;
    const spacing = parseFloat(style.letterSpacing) || 0;
    const widthOf = (text: string): number => context.measureText(text).width;
    const texts = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
    const range = document.createRange();
    for (let text = texts.nextNode() as Text | null; text; text = texts.nextNode() as Text | null) {
        for (let i = 0; i < text.length; i++) {
            const letter = text.data.charAt(i);
            if (/\s/.test(letter)) continue;
            range.setStart(text, i);
            range.setEnd(text, i + 1);
            const reported = range.getBoundingClientRect().left - box.left;
            const exact = widthOf(text.data.slice(0, i + 1)) - widthOf(letter) + spacing * i;
            // Safari rounds the place of a letter down to a whole pixel.
            const lost = Number.isInteger(reported) ? clamp(exact - reported, 0, 1) : 0;
            context.fillText(letter, padX + reported + lost, baseline);
        }
    }
};

// The sky reaches the bowl of an ü only between its dots, and snow would stand there as a block.
const clearBowls = (ground: Float32Array, mask: Uint8Array, columns: number): void => {
    const hangsOver = (x: number, floor: number): boolean =>
        mask[Math.round((ground[x] + floor) / 2) * columns + x] <= INK;
    let start = 0;
    for (let x = 1; x < columns; x++) {
        const drop = ground[x] - ground[x - 1];
        if (Math.abs(drop) < LEDGE * density) continue;
        if (start && drop < 0 && hangsOver(x, ground[x - 1])) ground.fill(NOWHERE, start, x);
        start = drop > 0 && hangsOver(x - 1, ground[x]) ? x : 0;
    }
};

export const outlineOfText = (
    element: HTMLElement,
    canvas: HTMLCanvasElement,
    frame: Frame,
): Outline => {
    const { columns, rows } = frame;
    const context = context2d(createCanvas(columns, rows), { willReadFrequently: true });
    drawLetters(context, element, canvas, frame);

    const ink = context.getImageData(0, 0, columns, rows).data;
    const mask = new Uint8Array(columns * rows);
    for (let i = 0; i < mask.length; i++) mask[i] = ink[i * 4 + 3];

    const ground = emptyGround(columns);
    // Browsers that hide canvases from trackers return noise, even in the empty top row.
    if (mask.subarray(0, columns).some((alpha) => alpha > INK)) return { ground, mask };
    for (let x = 0; x < columns; x++) {
        for (let y = 0; y < rows; y++) {
            const alpha = mask[y * columns + x];
            if (alpha <= INK) continue;
            ground[x] = y - (alpha - INK) / (255 - INK) + 1;
            break;
        }
    }
    clearBowls(ground, mask, columns);
    return { ground, mask };
};

export const outlineOfBox = (element: HTMLElement, { columns, padX, padTop }: Frame): Outline => {
    const width = element.offsetWidth;
    const corner = parseFloat(getComputedStyle(element).borderTopLeftRadius) || 0;
    const radius = Math.min(corner, width / 2);
    const ground = emptyGround(columns);
    for (let x = 0; x < columns; x++) {
        const across = x / density - padX;
        if (across < 0 || across > width) continue;
        const edge = Math.min(across, width - across);
        const inset = radius - edge;
        const drop = edge < radius ? radius - Math.sqrt(radius * radius - inset * inset) : 0;
        ground[x] = (padTop + drop) * density;
    }
    return { ground, mask: null };
};
