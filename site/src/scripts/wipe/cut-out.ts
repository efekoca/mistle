import { context2d, createCanvas } from '../lib/dom';
import type { Size } from './geometry';

interface Box {
    x: number;
    y: number;
    width: number;
    height: number;
}

export const cutOut = (
    picture: HTMLImageElement,
    size: Size,
    { x, y, width, height }: Box,
    trace: (context: CanvasRenderingContext2D) => void,
): HTMLCanvasElement => {
    const canvas = createCanvas(width, height);
    const context = context2d(canvas);
    context.imageSmoothingQuality = 'high';
    context.beginPath();
    trace(context);
    context.closePath();
    context.fill();
    context.globalCompositeOperation = 'source-in';
    context.drawImage(picture, -x, -y, size.width, size.height);
    return canvas;
};
