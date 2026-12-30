// Tonans' interface asks its local server for everything. Here the server is the program itself, in a worker.
const version = new URL(import.meta.url).search;
const firstVisit = !(await indexedDB.databases?.() ?? [{ name: 'tonans' }]).some(({ name }) => name === 'tonans');
const worker = new Worker('worker.js' + version, { type: 'module' });
const waiting = new Map();
let last = 0;
worker.onmessage = ({ data }) => { waiting.get(data.id)(data); waiting.delete(data.id); };

const network = window.fetch.bind(window);
window.fetch = async (path, options = {}) => {
  const { method = 'GET', headers = {}, body = '' } = options;
  if (typeof path !== 'string' || !path.startsWith('/api/')) return network(path, options);
  const bytes = typeof body === 'string' ? new TextEncoder().encode(body) : new Uint8Array(await new Response(body).arrayBuffer());
  const lower = Object.fromEntries(Object.entries(headers).map(([name, value]) => [name.toLowerCase(), value]));
  const id = ++last;
  const reply = await new Promise((resolve) => {
    waiting.set(id, resolve);
    worker.postMessage({ id, method, path, headers: lower, body: bytes }, [bytes.buffer]);
  });
  if (reply.failed) throw new TypeError(reply.failed);
  return new Response(reply.body, { status: reply.status, headers: reply.headers });
};
window.__TONANS_BOOT__ = { token: 'page' };
await import('./app.js' + version);

if (firstVisit) {
  // Show the demonstration's results rather than an unrun form.
  // A project opens on its scenarios; going on before that would be undone by it.
  const ready = setInterval(() => {
    if (document.getElementById('view-scenarios').classList.contains('hidden')) return;
    clearInterval(ready);
    for (const key of ['3', 'Enter']) document.dispatchEvent(new KeyboardEvent('keydown', { key, ctrlKey: true }));
  }, 50);
}
