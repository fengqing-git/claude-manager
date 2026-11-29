import childProcess from 'node:child_process';
import dgram from 'node:dgram';
import dns from 'node:dns';
import http from 'node:http';
import http2 from 'node:http2';
import https from 'node:https';
import { syncBuiltinESMExports } from 'node:module';
import net from 'node:net';
import tls from 'node:tls';

const unavailable = () => {
  throw new Error('Host network access and child processes are unavailable in managed DevTools.');
};

export function blockHostNetwork() {
  globalThis.fetch = async () => unavailable();
  for (const name of ['WebSocket', 'WebSocketStream', 'EventSource']) {
    if (name in globalThis) {
      Object.defineProperty(globalThis, name, { value: class { constructor() { unavailable(); } } });
    }
  }
  for (const module of [http, https]) {
    module.request = unavailable;
    module.get = unavailable;
    module.Agent.prototype.createConnection = unavailable;
  }
  http2.connect = unavailable;
  net.connect = unavailable;
  net.createConnection = unavailable;
  net.Socket.prototype.connect = unavailable;
  net.Server.prototype.listen = unavailable;
  tls.connect = unavailable;
  dgram.createSocket = unavailable;
  for (const method of ['send', 'connect', 'bind']) dgram.Socket.prototype[method] = unavailable;
  for (const module of [dns, dns.promises, dns.Resolver.prototype, dns.promises.Resolver.prototype]) {
    for (const name of Object.getOwnPropertyNames(module)) {
      if (/^(lookup|resolve|reverse)/.test(name) && typeof module[name] === 'function') {
        module[name] = unavailable;
      }
    }
  }
  for (const name of ['exec', 'execFile', 'execSync', 'execFileSync', 'spawn', 'spawnSync', 'fork']) {
    childProcess[name] = unavailable;
  }
  syncBuiltinESMExports();
}
