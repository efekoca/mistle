const lessMotion = window.matchMedia('(prefers-reduced-motion: reduce)');

export const reducedMotion = lessMotion.matches;
export const finePointer = window.matchMedia('(hover: hover) and (pointer: fine)').matches;
export const safari = navigator.vendor.startsWith('Apple');
export const iPhone = navigator.userAgent.includes('iPhone');

export const screenDensity = (): number => Math.min(2, window.devicePixelRatio || 1);

export const reloadOnMotionChange = (): void =>
    lessMotion.addEventListener('change', () => window.location.reload());

// Browsers don't report a move to a screen with another density, so it is passed on as a resize.
export const watchScreenDensity = (): void => {
    const change = (): void => {
        window.dispatchEvent(new Event('resize'));
        watchScreenDensity();
    };
    window
        .matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`)
        .addEventListener('change', change, { once: true });
};
