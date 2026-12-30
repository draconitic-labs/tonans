// node test.mjs FOLDER : the built page's program, driven through the routes the interface uses.
import { readFile } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';
import assert from 'node:assert/strict';
const at = pathToFileURL(process.argv[2] + '/');
const { start } = await import(new URL('engine.js', at));
const module = await WebAssembly.compile(await readFile(new URL('tonans.wasm', at)));
const json = (reply) => JSON.parse(new TextDecoder().decode(reply.body));
const body = (value) => new TextEncoder().encode(JSON.stringify(value));
const none = new Uint8Array();

let tonans = await start(module);
const session = json(tonans.request('GET', '/api/session', {}, none));
const demo = `/api/projects/${encodeURIComponent(session.demo_project)}`;
console.log(session.app_version, session.demo_project, json(tonans.request('GET', '/api/projects', {}, none)).projects.map((p) => p.name));
const opened = tonans.request('GET', demo, {}, none);
assert.equal(opened.status, 200);
const saved = tonans.request('PUT', demo, { 'x-tonans-revision': Object.fromEntries(opened.headers)['x-tonans-revision'] }, opened.body);
assert.equal(saved.status, 200, new TextDecoder().decode(saved.body.subarray(0, 300)));
let began = performance.now();
const run = tonans.request('POST', demo + '/run', {}, body({}));
console.log('run', run.status, Math.round(performance.now() - began), 'ms', run.body.length, 'bytes');
if (run.status !== 200) console.log(new TextDecoder().decode(run.body));
const written = tonans.request('POST', demo + '/export', {}, body({}));
if (written.status !== 200) console.log(new TextDecoder().decode(written.body));
const bundle = json(written);
for (const { filename } of bundle.artifacts) {
  const file = tonans.request('GET', `${demo}/exports/${encodeURIComponent(bundle.key)}/${encodeURIComponent(filename)}`, {}, none);
  assert.equal(file.status, 200, filename);
  console.log('  ', filename, file.body.length);
}
assert.equal(tonans.request('POST', '/api/projects', {}, body({ name: 'Barn', timezone: 'America/Chicago' })).status, 200);
const kept = tonans.projects();
tonans = await start(module, kept);
assert.deepEqual(json(tonans.request('GET', '/api/projects', {}, none)).projects.map((p) => p.name).sort(), ['Barn', session.demo_project].sort());
assert.equal(tonans.request('GET', '/api/nothing', {}, none).status, 404);
console.log('ok');
