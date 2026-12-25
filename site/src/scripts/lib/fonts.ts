const HEADLINE = '800 100px "Mistle Sans"';
const LONGEST_WAIT = 2500;

export const isHeadlineFontLoaded = (): boolean => document.fonts.check(HEADLINE);

export const headlineFontOrTimeout = (): Promise<unknown> =>
    Promise.race([
        document.fonts.load(HEADLINE).catch(() => undefined),
        new Promise((resolve) => setTimeout(resolve, LONGEST_WAIT)),
    ]);
