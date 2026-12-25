import { readFile } from 'node:fs/promises';
import { basename, resolve } from 'node:path';
import { build, type Plugin } from 'esbuild';

const RIG = resolve('../tools/cat-rig');
const NOTICE =
    '/* Drawn with three.js, Copyright 2010-2025 three.js authors, MIT License: see licenses.txt. */\n';

// src/live-kiri/tailor.js first sews a rough version of each coat, small and without tufts.
const PATCHES: Record<string, [string, string]> = {
    'shape.js': [
        'export function paint(name, w, h, fn, unlit = false) {',
        `$&
  const grain = self.GRAIN ?? 1;
  w = Math.max(16, Math.round(w / grain));
  h = Math.max(16, Math.round(h / grain));`,
    ],
    'fluff.js': [
        'const material = paint(name, w, h, pigment);',
        `$&
  if (self.GRAIN > 1) return material;`,
    ],
};

const roughCoats: Plugin = {
    name: 'rough-coats',
    setup({ onLoad }) {
        onLoad({ filter: /cat-rig[\\/](shape|fluff)\.js$/ }, async ({ path }) => {
            const source = await readFile(path, 'utf8');
            const [from, to] = PATCHES[basename(path)];
            if (!source.includes(from)) throw new Error(`${path} no longer has "${from}"`);
            return { contents: source.replace(from, to), resolveDir: RIG };
        });
    },
};

export const bundleLiveKiri = async (): Promise<string> => {
    const { outputFiles } = await build({
        entryPoints: ['src/live-kiri/worker.js'],
        alias: { rig: RIG, three: resolve('node_modules/three') },
        bundle: true,
        minify: true,
        write: false,
        format: 'iife',
        target: 'es2022',
        legalComments: 'none',
        plugins: [roughCoats],
        // tsconfig.json is for the page. It would put "use strict" in front of the rig.
        tsconfigRaw: {},
    });
    return `${NOTICE}window.KIRI_WORKER=${JSON.stringify(outputFiles[0].text)};\n`;
};
