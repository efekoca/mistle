import { readdir, readFile } from 'node:fs/promises';
import { get as getPlain } from 'node:http';
import { join, relative } from 'node:path';
import { connect } from 'node:tls';
import release from './release.json' with { type: 'json' };

const site = new URL(process.argv[2] ?? 'https://getmistle.app');
const { hostname } = site;
const RELEASES = 'https://github.com/efekoca/mistle/releases';
const DMG = `${RELEASES}/latest/download/Mistle.dmg`;
const FOREVER = 'max-age=31536000';
const AT_ONCE = 6;

let failures = 0;

const check = async (name: string, test: () => Promise<string | void>): Promise<void> => {
    try {
        const detail = await test();
        console.log(`  ok    ${name}${detail ? `: ${detail}` : ''}`);
    } catch (error) {
        failures++;
        const { message, cause } = error as Error;
        console.log(`  FAIL  ${name}: ${(cause as Error | undefined)?.message ?? message}`);
    }
};

const expect = (condition: unknown, message: string): void => {
    if (!condition) throw new Error(message);
};

const open = (path: string, options: RequestInit = {}): Promise<Response> =>
    fetch(new URL(path, site), { redirect: 'manual', ...options });

const header = (response: Response, name: string): string => response.headers.get(name) ?? '';

const expectFile = async (path: string, type: string, cache: string): Promise<string> => {
    const response = await open(path);
    expect(response.status === 200, `answered ${response.status}`);
    expect(
        header(response, 'content-type').startsWith(type),
        `sent as ${header(response, 'content-type')}`,
    );
    expect(
        header(response, 'cache-control').includes(cache),
        `Cache-Control is "${header(response, 'cache-control')}"`,
    );
    const { byteLength } = await response.arrayBuffer();
    return byteLength < 1000 ? `${byteLength} bytes` : `${Math.round(byteLength / 1000)} KB`;
};

const expectRedirect = (address: string): Promise<string> =>
    new Promise((resolve, reject) => {
        const url = new URL(address);
        const follow = (status: number, location: string): void => {
            if (![301, 308].includes(status)) reject(new Error(`answered ${status}`));
            else if (!location.startsWith('https://')) reject(new Error(`leads to ${location}`));
            else resolve(`${status} to ${location}`);
        };
        if (url.protocol === 'https:') {
            fetch(url, { redirect: 'manual' }).then(
                (response) => follow(response.status, header(response, 'location')),
                reject,
            );
            return;
        }
        getPlain(url, (response) => {
            response.resume();
            follow(response.statusCode ?? 0, response.headers.location ?? '');
        }).on('error', reject);
    });

const daysLeftOnCertificate = (host: string): Promise<string> =>
    new Promise((resolve, reject) => {
        const socket = connect({ host, port: 443, servername: host }, () => {
            const end = new Date(socket.getPeerCertificate().valid_to);
            socket.end();
            resolve(`valid for ${Math.round((end.getTime() - Date.now()) / 86_400_000)} more days`);
        });
        socket.on('error', reject);
    });

const sendsWhatWasBuilt = async (file: string): Promise<boolean> => {
    const response = await open(`/${file}`);
    const sent = Buffer.from(await response.arrayBuffer());
    return response.ok && sent.equals(await readFile(join('dist', file)));
};

const built = await readdir('dist');
const assets = built.find((name) => name.startsWith('assets-')) ?? '';
const script = built.find((name) => /^mistle-.*\.js$/.test(name)) ?? '';

console.log(`Address (${hostname})`);
await check('certificate', () => daysLeftOnCertificate(hostname));
await check('certificate for www', () => daysLeftOnCertificate(`www.${hostname}`));
await check('http leads to https', () => expectRedirect(`http://${hostname}/`));
await check('www leads to the bare name', () => expectRedirect(`https://www.${hostname}/`));

console.log('Page');
await check('is the newest build', async () => {
    const page = await readFile('dist/index.html', 'utf8');
    expect(
        page.includes(`${release.megabytes}&nbsp;MB`),
        'dist shows another size, build it again',
    );
    const response = await open('/');
    expect(response.status === 200, `answered ${response.status}`);
    expect((await response.text()) === page, 'differs from dist/index.html');
});
await check('is there in Turkish', async () => {
    const response = await open('/tr/');
    expect(response.status === 200, `answered ${response.status}`);
    const page = await readFile('dist/tr/index.html', 'utf8');
    expect((await response.text()) === page, 'differs from dist/tr/index.html');
});
await check('is compressed', async () => {
    const encoding = header(
        await open('/', { headers: { 'accept-encoding': 'br, gzip' } }),
        'content-encoding',
    );
    expect(['br', 'gzip', 'zstd'].includes(encoding), 'sent without compression');
    return encoding;
});
await check('is checked for changes on every visit', async () => {
    expect(
        header(await open('/'), 'cache-control').includes('no-cache'),
        'no "no-cache" in Cache-Control',
    );
});
await check('security headers', async () => {
    const response = await open('/');
    const missing = ['content-security-policy', 'x-content-type-options', 'referrer-policy'].filter(
        (name) => !response.headers.has(name),
    );
    expect(!missing.length, `missing ${missing.join(', ')}`);
});
await check('unknown address shows the 404 page', async () => {
    const response = await open('/no/such/page');
    expect(response.status === 404, `answered ${response.status}`);
    expect((await response.text()).includes('Nothing here'), 'shows another page');
});

console.log('Files');
await check('have all arrived whole', async () => {
    const entries = await readdir('dist', { recursive: true, withFileTypes: true });
    const files = entries
        .filter((entry) => entry.isFile() && !entry.name.startsWith('.'))
        .map((entry) => relative('dist', join(entry.parentPath, entry.name)));
    const broken: string[] = [];
    for (let i = 0; i < files.length; i += AT_ONCE) {
        const some = files.slice(i, i + AT_ONCE);
        const areWhole = await Promise.all(some.map(sendsWhatWasBuilt));
        broken.push(...some.filter((_, j) => !areWhole[j]));
    }
    expect(!broken.length, `missing or different: ${broken.join(', ')}`);
    return `${files.length} files`;
});
await check('script', () => expectFile(`/${script}`, 'text/javascript', FOREVER));
await check('AVIF picture', () =>
    expectFile(`/${assets}/kiri-ginger-700.avif`, 'image/avif', FOREVER),
);
await check('WebP picture', () => expectFile(`/${assets}/postcard.webp`, 'image/webp', FOREVER));
await check('font', () => expectFile(`/${assets}/fonts/mistle-sans.woff2`, 'font/woff2', FOREVER));
await check('preview for links', () => expectFile('/og.png', 'image/png', 'no-cache'));
await check('preview in Turkish', () => expectFile('/og-tr.png', 'image/png', 'no-cache'));
await check('robots.txt', () => expectFile('/robots.txt', 'text/plain', 'no-cache'));
await check('sitemap.xml', () => expectFile('/sitemap.xml', 'application/xml', 'no-cache'));

console.log('App');
let bytes = '';
await check('Mistle can be downloaded', async () => {
    const response = await fetch(DMG, { method: 'HEAD' });
    expect(response.ok, `GitHub answered ${response.status}`);
    bytes = header(response, 'content-length');
    const megabytes = Math.round(Number(bytes) / 1e6);
    expect(
        megabytes === release.megabytes,
        `it is ${megabytes} MB, the page says ${release.megabytes} MB`,
    );
    return `${megabytes} MB`;
});
await check('appcast.xml offers the same file', async () => {
    const response = await open('/appcast.xml', { redirect: 'follow' });
    expect(response.ok, `answered ${response.status}`);
    expect((await response.text()).includes(`length="${bytes}"`), 'offers another one');
});
await check('linux-update.txt offers a version that is there', async () => {
    const response = await open('/linux-update.txt', { redirect: 'follow' });
    const [, announced = ''] = (await response.text()).split('\n');
    const { version, images } = JSON.parse(announced) as {
        version: string;
        images: Record<string, { size: number }>;
    };
    for (const [machine, { size }] of Object.entries(images)) {
        const image = `${RELEASES}/download/v${version}/Mistle-${machine}.AppImage`;
        const { headers } = await fetch(image, { method: 'HEAD' });
        expect(Number(headers.get('content-length')) === size, `${image} isn't ${size} bytes`);
    }
    return version;
});

console.log(failures ? `\n${failures} to look at` : '\nEverything is in place');
process.exit(failures ? 1 : 0);
