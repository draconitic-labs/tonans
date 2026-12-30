// node build.mjs WASM WASI_SHIM_DIST OUT : put the page together from the interface in ../../tonans-app/ui.
import { cp, mkdir, readFile, writeFile, readdir, rm } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { pathToFileURL } from 'node:url';
const [wasm, shim, out] = process.argv.slice(2);
const here = new URL('./', import.meta.url), ui = new URL('../../tonans-app/ui/', here);
const read = (name, base = ui) => readFile(new URL(name, base), 'utf8');
await rm(out, { recursive: true, force: true });
await mkdir(out + '/wasi', { recursive: true });
await cp(new URL('fonts', ui), out + '/fonts', { recursive: true });
for (const name of await readdir(shim)) if (name.endsWith('.js')) await cp(`${shim}/${name}`, `${out}/wasi/${name}`);
for (const [from, to] of [['../LICENSE-MIT', 'wasi/LICENSE-MIT.txt'], ['../LICENSE-APACHE', 'wasi/LICENSE-APACHE.txt']]) await cp(`${shim}/${from}`, `${out}/${to}`);
await cp(wasm, out + '/tonans.wasm');
await cp(new URL('favicon.svg', ui), out + '/favicon.svg');
await cp(new URL('../../../LICENSE', here), out + '/LICENSE.txt');
for (const name of ['engine.js', 'worker.js', 'web.js', 'THIRD-PARTY-NOTICES.txt']) await cp(new URL(name, here), `${out}/${name}`);

const { start } = await import(pathToFileURL(out + '/engine.js'));
const tonans = await start(await WebAssembly.compile(await readFile(wasm)));
const palette = new TextDecoder().decode(tonans.request('GET', '/palette.css', {}, new Uint8Array()).body);
const styles = palette + '\n' + (await read('styles.css')).replaceAll('url("/fonts/', 'url("fonts/') + '\n' + (await read('web.css', here));
await writeFile(out + '/styles.css', styles);
await writeFile(out + '/logic.mjs', await read('logic.mjs'));

const stamp = createHash('sha256');
for (const name of ['tonans.wasm', 'styles.css', 'engine.js', 'worker.js', 'web.js', 'logic.mjs']) stamp.update(await readFile(`${out}/${name}`));
stamp.update(await read('app.js'));
const v = '?v=' + stamp.digest('hex').slice(0, 10);
const once = (text, from, to) => { if (text.split(from).length !== 2) throw new Error('expected once: ' + from); return text.replace(from, () => to); };
await writeFile(out + '/app.js', once(await read('app.js'), "'/logic.mjs'", "'./logic.mjs" + v + "'"));
await writeFile(out + '/worker.js', once(await read('worker.js', here), "'./engine.js'", `'./engine.js${v}'`));

const HEAD = (await read('head.html', here)).trim();
let page = await read('index.html');
page = page.replace(/<title>[\s\S]*?<\/title>/, () => HEAD).replaceAll('="/favicon.svg"', '="favicon.svg"');
page = once(page, '<link rel="stylesheet" href="/palette.css">\n', '');
page = once(page, '"/styles.css"', `"styles.css${v}"`);
page = once(page, '<script src="/app.js" type="module"></script>', `<script src="web.js${v}" type="module"></script>`);
page = once(page, '<div class="brand">', '<a class="brand" href="/tonans">');
page = once(page, '<span class="brand-name">Tonans</span>\n  </div>', '<span class="brand-name">Tonans</span>\n  </a>');
page = once(page, '<button id="quit" type="button">Stop server</button>', '<a class="get" href="/tonans#get">Download</a>\n    <button id="quit" type="button" hidden></button>');
page = once(page, '<span id="workspace-path" class="footer-path"></span>', '<span class="footer-path">Projects are kept in this browser</span>\n  <span id="workspace-path" hidden></span>');
await writeFile(out + '/index.html', page);
