const canBeSelected = (target: EventTarget): boolean => {
    let element = target instanceof Element ? target : null;
    for (; element; element = element.parentElement) {
        const style = getComputedStyle(element);
        const select = style.webkitUserSelect || style.userSelect;
        if (select !== 'auto') return select !== 'none';
    }
    return true;
};

const isPlainLink = (target: EventTarget | null): boolean =>
    target instanceof Element && target.closest('nav') !== null;

export const guardAgainstDragging = (): void => {
    let pressed: EventTarget | null = null;
    const release = (): void => {
        pressed = null;
    };

    document.addEventListener('dragstart', (event) => {
        if (!isPlainLink(event.target)) event.preventDefault();
    });
    const press = ({ target }: MouseEvent): void => {
        pressed = target;
    };
    document.addEventListener('mousedown', press, true);
    for (const type of ['mouseup', 'dragend', 'keydown']) {
        document.addEventListener(type, release, true);
    }
    // Safari starts selecting even where nothing can be selected, and turns the next paragraph blue.
    document.addEventListener('selectstart', (event) => {
        if (pressed && !canBeSelected(pressed)) event.preventDefault();
    });
};
