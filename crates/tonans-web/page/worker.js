// Runs the program off the page's own thread, and keeps its projects in this browser.
import { start } from './engine.js';

const opened = new Promise((resolve) => {
  const ask = indexedDB.open('tonans', 1);
  ask.onupgradeneeded = () => ask.result.createObjectStore('projects');
  ask.onsuccess = () => resolve(ask.result);
  ask.onerror = () => resolve(null); // a private window may refuse; projects then last as long as the page
});
const done = (ask) => new Promise((resolve, reject) => { ask.onsuccess = () => resolve(ask.result); ask.onerror = () => reject(ask.error); });

async function kept() {
  const store = (await opened)?.transaction('projects').objectStore('projects');
  if (!store) return [];
  const [names, files] = await Promise.all([done(store.getAllKeys()), done(store.getAll())]);
  return names.map((name, i) => [name, files[i]]);
}
async function keep(projects) {
  const store = (await opened)?.transaction('projects', 'readwrite').objectStore('projects');
  if (!store) return;
  store.clear();
  for (const [name, bytes] of projects) if (!name.startsWith('.')) store.put(bytes, name);
}

const engine = (async () => {
  const [module, projects] = await Promise.all([
    WebAssembly.compileStreaming(fetch(new URL('tonans.wasm' + self.location.search, import.meta.url))),
    kept().catch(() => []),
  ]);
  return start(module, projects);
})();

self.onmessage = async ({ data: { id, method, path, headers, body } }) => {
  try {
    const tonans = await engine;
    const reply = tonans.request(method, path, headers, body);
    self.postMessage({ id, ...reply }, [reply.body.buffer]);
    if (method === 'PUT' || path === '/api/projects' && method === 'POST' || path.endsWith('/import')) keep(tonans.projects()).catch(() => {});
  } catch (error) {
    self.postMessage({ id, failed: String(error) });
  }
};
