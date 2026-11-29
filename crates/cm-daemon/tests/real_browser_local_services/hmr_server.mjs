import fs from 'node:fs/promises';
import path from 'node:path';
import readline from 'node:readline';
import {createServer} from 'vite';

const lines = readline.createInterface({input: process.stdin, crlfDelay: Infinity});
const iterator = lines[Symbol.asyncIterator]();
const first = await iterator.next();
if (first.done || first.value.length > 4096) throw Error('missing bounded fixture config');
const {nonce, root, port} = JSON.parse(first.value);
if (!/^[a-f0-9]{32}-[ab]$/.test(nonce) || !path.isAbsolute(root) || !Number.isInteger(port) || port < 1 || port > 65535) throw Error('invalid HMR fixture config');
const base = '/' + nonce + '/';
const project = path.join(root, 'project');
await fs.mkdir(project, {mode: 0o700});
const index = '<!doctype html><body data-hmr-fixture="' + nonce + '"><div id="value"></div><script type="module" src="/main.mjs"></script></body>';
const main = `import {value} from './value.mjs';
window.cmHmrSentinel=crypto.randomUUID();window.cmHmrUpdates=0;
document.querySelector('#value').textContent=value;
if(!import.meta.hot)throw Error('Vite HMR missing');
import.meta.hot.accept('./value.mjs',module=>{document.querySelector('#value').textContent=module.value;window.cmHmrUpdates++;});`;
await fs.writeFile(path.join(project, 'index.html'), index, {flag: 'wx'});
await fs.writeFile(path.join(project, 'main.mjs'), main, {flag: 'wx'});
await fs.writeFile(path.join(project, 'value.mjs'), 'export const value=' + JSON.stringify('initial:' + nonce) + ';\n', {flag: 'wx'});
const server = await createServer({root: project, base, configFile: false, envFile: false,
  publicDir: false, logLevel: 'silent', clearScreen: false,
  server: {host: '127.0.0.1', port, strictPort: true, open: false,
    allowedHosts: ['localhost', '127.0.0.1'],
    watch: {usePolling: true, interval: 100}, fs: {strict: true, allow: [project]}},
  optimizeDeps: {noDiscovery: true, include: []}});
try {
  await server.listen();
  console.log(JSON.stringify({stage: 'ready', nonce, port, node: process.versions.node, vite: '8.3.1'}));
  for await (const line of iterator) {
    if (line.length > 4096) throw Error('oversized HMR command');
    const command = JSON.parse(line);
    if (command.op === 'update' && command.nonce === nonce) {
      await fs.writeFile(path.join(project, 'value.mjs'), 'export const value=' + JSON.stringify('updated:' + nonce) + ';\n');
      console.log(JSON.stringify({stage: 'updated', nonce}));
    } else if (command.op === 'stop' && command.nonce === nonce) {
      break;
    } else { throw Error('invalid HMR command'); }
  }
} finally {
  await server.close();
  lines.close();
}
