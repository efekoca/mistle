export interface Bounds {
    left: number;
    right: number;
    top: number;
    bottom: number;
    width: number;
    height: number;
}

export const NOWHERE: Bounds = { left: 0, right: 0, top: 0, bottom: 0, width: 0, height: 0 };

export const boundsOnPage = (element: Element): Bounds => {
    const { left, right, top, bottom, width, height } = element.getBoundingClientRect();
    const { scrollY } = window;
    return { left, right, top: top + scrollY, bottom: bottom + scrollY, width, height };
};
