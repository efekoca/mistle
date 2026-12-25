export const find = <T extends Element = HTMLElement>(
    selector: string,
    root: ParentNode = document,
): T => {
    const element = root.querySelector<T>(selector);
    if (!element) throw new Error(`Nothing matches ${selector}`);
    return element;
};

export const findAll = <T extends Element = HTMLElement>(
    selector: string,
    root: ParentNode = document,
): T[] => [...root.querySelectorAll<T>(selector)];

export const createCanvas = (width: number, height: number): HTMLCanvasElement => {
    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    return canvas;
};

export const context2d = (
    canvas: HTMLCanvasElement,
    options?: CanvasRenderingContext2DSettings,
): CanvasRenderingContext2D => {
    const context = canvas.getContext('2d', options);
    if (!context) throw new Error('This browser cannot draw on a canvas');
    return context;
};

export const hideFromReaders = <T extends Element>(element: T): T => {
    element.setAttribute('aria-hidden', 'true');
    return element;
};
