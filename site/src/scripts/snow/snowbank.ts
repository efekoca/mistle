import { boundsOnPage, NOWHERE } from './bounds';

export class Snowbank {
    bounds = NOWHERE;
    private readonly element: Element;

    constructor(element: Element) {
        this.element = element;
    }

    locate(): void {
        this.bounds = boundsOnPage(this.element);
    }
}
