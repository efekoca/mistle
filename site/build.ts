import { createHash } from 'node:crypto';
import { cp, mkdir, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { build } from 'esbuild';
import { bundleLiveKiri } from './live-kiri.ts';
import release from './release.json' with { type: 'json' };

const OUT = process.env.OUT ?? 'dist';
const LIVE_KIRI = join('src', 'assets', 'kiri-live.js');
const BROWSERS = ['chrome108', 'edge108', 'firefox108', 'safari16'];

const hash = (...contents: (string | Buffer)[]): string => {
    const sum = createHash('sha256');
    for (const content of contents) sum.update(content);
    return sum.digest('hex').slice(0, 10);
};

const filesIn = async (folder: string): Promise<string[]> => {
    const entries = await readdir(folder, { recursive: true, withFileTypes: true });
    return entries
        .filter((entry) => entry.isFile() && !entry.name.startsWith('.'))
        .map((entry) => join(entry.parentPath, entry.name))
        .sort();
};

const bundle = async (entry: string, define: Record<string, string> = {}): Promise<string> => {
    const { outputFiles } = await build({
        entryPoints: [entry],
        bundle: true,
        minify: true,
        write: false,
        format: 'iife',
        target: BROWSERS,
        external: ['assets/*'],
        loader: { '.glsl': 'text' },
        define,
    });
    return outputFiles[0].text.trim();
};

const fill = (template: string, values: Record<string, string>): string =>
    Object.entries(values).reduce((text, [mark, value]) => {
        if (!text.includes(mark)) throw new Error(`The page has no ${mark}`);
        return text.replaceAll(mark, () => value);
    }, template);

const withStyles = async (path: string): Promise<string> => {
    let page = await readFile(path, 'utf8');
    for (const [link, entry] of page.matchAll(/<link rel="stylesheet" href="(.+)" \/>/g)) {
        const styles = await bundle(`src/${entry}`);
        page = page.replace(link, () => `<style>${styles}</style>`);
    }
    return page;
};

const trim = (page: string): string => page.replaceAll(/\n\s+/g, '\n');

const liveKiri = await bundleLiveKiri();
const assetFiles = [...(await filesIn('src/assets')), LIVE_KIRI].sort();
const contents = assetFiles.map((file) => (file === LIVE_KIRI ? liveKiri : readFile(file)));
const assets = `assets-${hash(...(await Promise.all(contents)))}`;
const script = await bundle('src/scripts/main.ts', { ASSETS: JSON.stringify(assets) });
const scriptName = `mistle-${hash(script)}.js`;

const front = fill(await withStyles('src/index.html'), {
    '{{megabytes}}': String(release.megabytes),
    '{{latest}}': 'https://github.com/efekoca/mistle/releases/latest',
    'scripts/main.ts': scriptName,
    'assets/': `${assets}/`,
});
const notFound = fill(await withStyles('src/404.html'), {
    'assets/': `/${assets}/`,
});

await rm(OUT, { recursive: true, force: true });
await mkdir(OUT, { recursive: true });
await cp('public', OUT, { recursive: true });
await cp('src/assets', join(OUT, assets), { recursive: true });
await writeFile(join(OUT, assets, 'kiri-live.js'), liveKiri);
await writeFile(join(OUT, scriptName), script);
await writeFile(join(OUT, 'index.html'), trim(front));
await writeFile(join(OUT, '404.html'), trim(notFound));
