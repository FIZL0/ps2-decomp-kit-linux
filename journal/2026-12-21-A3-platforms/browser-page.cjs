// node make.cjs <test.wasm> <out.html>: a page that runs a wasm32-wasip1 libtest binary in the browser
// through a minimal WASI shim and writes its output into <pre id=out>.
const fs = require('node:fs');
const [wasmPath, outPath] = process.argv.slice(2);
const b64 = fs.readFileSync(wasmPath).toString('base64');
const page = `<!doctype html><meta charset=utf-8><title>platforms in the browser</title>
<pre id=out>running...</pre>
<script>
const out = [];
let mem;
const dv = () => new DataView(mem.buffer);
const td = new TextDecoder();
const te = new TextEncoder();
const args = ['platforms.wasm'];
class Exit { constructor(c) { this.code = c; } }
const w = {
  args_sizes_get(pc, ps) { dv().setUint32(pc, args.length, true); dv().setUint32(ps, args.reduce((n, a) => n + te.encode(a).length + 1, 0), true); return 0; },
  args_get(pv, pb) { let o = pb; args.forEach((a, k) => { dv().setUint32(pv + 4 * k, o, true); const b = te.encode(a + '\\0'); new Uint8Array(mem.buffer, o, b.length).set(b); o += b.length; }); return 0; },
  environ_sizes_get(pc, ps) { dv().setUint32(pc, 0, true); dv().setUint32(ps, 0, true); return 0; },
  environ_get() { return 0; },
  clock_time_get(id, prec, p) { dv().setBigUint64(p, BigInt(Math.round(performance.now() * 1e6)), true); return 0; },
  random_get(p, n) { crypto.getRandomValues(new Uint8Array(mem.buffer, p, n)); return 0; },
  fd_write(fd, iovs, n, pw) { let t = 0; for (let k = 0; k < n; k++) { const p = dv().getUint32(iovs + 8 * k, true), l = dv().getUint32(iovs + 8 * k + 4, true); out.push(td.decode(new Uint8Array(mem.buffer, p, l))); t += l; } dv().setUint32(pw, t, true); return 0; },
  fd_fdstat_get(fd, p) { new Uint8Array(mem.buffer, p, 24).fill(0); dv().setUint8(p, 2); return 0; },
  fd_prestat_get() { return 8; },
  proc_exit(c) { throw new Exit(c); },
  sched_yield() { return 0; },
};
const imports = { wasi_snapshot_preview1: new Proxy(w, { get: (t, k) => t[k] || (() => 52) }) };
const bytes = Uint8Array.from(atob('${b64}'), c => c.charCodeAt(0));
let code = 0;
try {
  const inst = new WebAssembly.Instance(new WebAssembly.Module(bytes), imports);
  mem = inst.exports.memory;
  inst.exports._start();
} catch (e) { code = e instanceof Exit ? e.code : 'error: ' + e; }
document.getElementById('out').textContent = out.join('') + '\\nexit ' + code + '\\nuser agent: ' + navigator.userAgent + '\\n';
</script>
`;
fs.writeFileSync(outPath, page);
