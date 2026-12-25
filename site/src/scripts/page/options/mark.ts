import { hideFromReaders } from '../../lib/dom';

export interface Option {
    label: HTMLElement;
    word: HTMLElement;
    input: HTMLInputElement;
}

export interface Mark {
    readonly element: HTMLElement;
    fit(options: Option[]): void;
    place(index: number): void;
    move(index: number, dt: number): boolean;
    draw(): void;
}

export const createMarkElement = (name: string): HTMLElement => {
    const element = hideFromReaders(document.createElement('div'));
    element.className = name;
    return element;
};

export const fontSizeOf = (element: Element): number =>
    parseFloat(getComputedStyle(element).fontSize);
