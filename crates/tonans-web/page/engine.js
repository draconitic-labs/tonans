// The compiled program and the folder it keeps its projects in. Used by the page's worker and by test.mjs.
import { WASI, File, Directory, OpenFile, PreopenDirectory, ConsoleStdout } from './wasi/index.js';

const text = new TextEncoder();
const HOME = 'Tonans';

/** Start the program with the projects it had last time, as `[file name, bytes]` pairs. */
export async function start(module, kept = []) {
  const projects = new Directory(new Map(kept.map(([name, bytes]) => [name, new File(bytes)])));
  const disk = new PreopenDirectory('/', new Map([[HOME, new Directory(new Map([['projects', projects]]))]]));
  const line = ConsoleStdout.lineBuffered((message) => console.error(message));
  const wasi = new WASI([], [], [new OpenFile(new File([])), line, line, disk], { debug: false });
  // This disk has no links, and the C library reads "not supported" as a broken path.
  wasi.wasiImport.path_readlink = () => 28; // EINVAL: not a link
  const { exports } = await WebAssembly.instantiate(module, { wasi_snapshot_preview1: wasi.wasiImport });
  wasi.initialize({ exports });
  if (exports.start() !== 0) throw new Error('Tonans could not open its workspace.');

  return {
    /** Every project as `[file name, bytes]`. */
    projects: () => [...projects.contents].filter(([, file]) => file instanceof File).map(([name, file]) => [name, file.data]),
    request(method, path, headers, body) {
      const head = text.encode(JSON.stringify([method, decodeURIComponent(path), headers]));
      const length = 4 + head.length + body.length;
      const at = exports.room(length);
      const memory = new Uint8Array(exports.memory.buffer, at, length);
      new DataView(memory.buffer, at).setUint32(0, head.length, true);
      memory.set(head, 4);
      memory.set(body, 4 + head.length);
      const size = exports.answer();
      if (!size) return { status: 413, headers: [], body: new Uint8Array() };
      const reply = new Uint8Array(exports.memory.buffer, exports.message(), size).slice();
      const split = 4 + new DataView(reply.buffer).getUint32(0, true);
      const [status, answered] = JSON.parse(new TextDecoder().decode(reply.subarray(4, split)));
      return { status, headers: answered, body: reply.slice(split) };
    },
  };
}
