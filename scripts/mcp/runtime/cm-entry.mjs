import { blockHostNetwork } from './cm-network-guard.mjs';
import { trustedArguments } from './cm-files.mjs';
import { ManagedBrowser } from './cm-browser-manager.mjs';
import { Multiplexer } from './cm-transport.mjs';
import { isLocalServiceTool, registerLocalServiceTools } from './cm-local-service-tools.mjs';

blockHostNetwork();
for (const name of ['log', 'info', 'warn', 'debug', 'error']) console[name] = () => {};

let server;
let mux;
let closing = false;

async function finish(code) {
  if (closing) return;
  closing = true;
  const timeout = setTimeout(() => process.exit(code || 1), 2000);
  try { await server?.close(); }
  catch { code = 1; }
  mux?.stop();
  clearTimeout(timeout);
  process.exit(code);
}

try {
  const files = trustedArguments(process.argv.slice(2));
  await import('./package/build/src/utils/polyfill.js');
  for (const name of ['DisposableStack', 'AsyncDisposableStack', 'SuppressedError']) {
    if (typeof globalThis[name] !== 'function') throw new Error('Required upstream runtime support is unavailable');
  }
  const [{ McpServer }, { ServerConfig }, { puppeteer, zod }] = await Promise.all([
    import('./package/build/src/index.js'),
    import('./package/build/src/config/ServerConfig.js'),
    import('./package/build/src/third_party/index.js'),
  ]);
  const config = ServerConfig.create({
    cliArgs: {
      usageStatistics: false,
      performanceCrux: false,
      sourceMaps: false,
      fileNavigations: false,
      watchConfig: false,
      allowUnrestrictedPaths: false,
      filesystemRoot: [files.artifacts.path, files.temporary.path, ...files.roots.map((root) => root.path)],
    },
    fileArgs: {},
    env: {},
    suppressUsageStatisticsNotice: true,
  });
  mux = new Multiplexer(process.stdin, process.stdout);
  files.setRootVerifier(() => mux.verifyRoots());
  mux.prepareMessage = (message) => message.method === 'tools/call' && isLocalServiceTool(message.params?.name)
    ? Promise.resolve(message) : files.prepare(message);
  mux.onend = (code) => { void finish(code); };
  const browserManager = new ManagedBrowser(mux, puppeteer);
  server = await McpServer.from(config, { browserManager });
  registerLocalServiceTools(server, zod, mux.localServices);
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
    process.once(signal, () => { void finish(0); });
  }
  await server.connect(mux.mcp);
} catch {
  process.stderr.write('Managed Chrome DevTools could not start safely.\n');
  await finish(1);
}
