// A key is what stands between two tags or two quotes, with its line breaks as single spaces.
const matching = (english: string): RegExp => {
    const text = english.replaceAll(/[$()*+./?[\\\]^{|}]/g, '\\$&').replaceAll(' ', '\\s+');
    return new RegExp(`(?<=[>"]\\s*)${text}(?=\\s*[<"])`, 'g');
};

const leftIn = (page: string): string[] => {
    const markup = page.replaceAll(/<script\b[\s\S]*?<\/script>/g, '');
    const texts = markup.matchAll(/(?:>|\s(?:alt|aria-label|data-label|data-alt)=")([^<>"]*)/g);
    return [...texts].map(([, text]) => text.trim()).filter((text) => /[a-z]{2}/i.test(text));
};

/** Fails if a key isn't on the page or if the page has text without a translation. */
export const translate = (page: string, words: Record<string, string>): string => {
    const longestFirst = Object.keys(words).sort((a, b) => b.length - a.length);
    const marked = longestFirst.reduce((text, english, index) => {
        const next = text.replaceAll(matching(english), `\0${index}\0`);
        if (next === text) throw new Error(`The page doesn't say "${english}"`);
        return next;
    }, page);
    const left = leftIn(marked);
    if (left.length) throw new Error(`Not translated: ${left.join(' | ')}`);
    return marked.replaceAll(/\0(\d+)\0/g, (_, index) => words[longestFirst[index]]);
};
