export const watchVisibility = (
    element: Element,
    listener: (isVisible: boolean) => void,
    rootMargin = '0px',
): void => {
    const observer = new IntersectionObserver(
        (entries) => listener(entries[entries.length - 1].isIntersecting),
        { rootMargin },
    );
    observer.observe(element);
};

export const whenVisible = (element: Element, listener: () => void, rootMargin: string): void => {
    const observer = new IntersectionObserver(
        (entries) => {
            if (!entries.some(({ isIntersecting }) => isIntersecting)) return;
            observer.disconnect();
            listener();
        },
        { rootMargin },
    );
    observer.observe(element);
};
