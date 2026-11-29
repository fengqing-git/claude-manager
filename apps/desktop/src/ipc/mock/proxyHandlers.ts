import { credentialsProblem, isValidPort, normalizeHost, proxyNameProblem } from '@/lib/validation';
import type { Methods } from '../methods';
import type { NewProxy, ProxyCredentials, ProxyServer, UpdateProxy } from '../types';
import type { MockProxy } from './fixtures';
import {
  checkDraft,
  checkProxy,
  exitFor,
  isUnreachableHost,
  reportProxyHealth,
} from './proxyChecks';
import { type ParsedMockLink, ProxyLinkError, parseMockLink } from './proxyLinks';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

function checkName(runtime: MockRuntime, name: string, except?: string): string {
  const trimmed = name.trim();
  const problem = proxyNameProblem(trimmed);
  if (problem) {
    runtime.fail('invalid_name', `invalid name ${JSON.stringify(trimmed)}`, {
      name: trimmed,
      problem,
    });
  }
  const lower = trimmed.toLowerCase();
  if (
    runtime.state.proxies.some(
      (entry) => entry.proxy.id !== except && entry.proxy.name.toLowerCase() === lower,
    )
  ) {
    runtime.fail('name_taken', `the name "${trimmed}" is already in use`, { name: trimmed });
  }
  return trimmed;
}

function checkHost(runtime: MockRuntime, host: string): string {
  const normalized = normalizeHost(host);
  return normalized ?? runtime.fail('invalid_host', `invalid host ${host}`, { host: host.trim() });
}

function checkPort(runtime: MockRuntime, port: number): number {
  return isValidPort(port) ? port : runtime.fail('invalid_port', 'port out of range');
}

function checkCredentials(runtime: MockRuntime, credentials: ProxyCredentials): ProxyCredentials {
  const problem = credentialsProblem(credentials.username, credentials.password);
  if (problem)
    runtime.fail('invalid_request', `invalid proxy credentials: ${problem}`, { problem });
  return credentials;
}

function readLink(runtime: MockRuntime, link: string): ParsedMockLink {
  try {
    return parseMockLink(link);
  } catch (error) {
    if (error instanceof ProxyLinkError) runtime.fail('proxy_link_invalid', error.message);
    throw error;
  }
}

/** A link defines the whole proxy, so the request must leave the address and credentials out. */
function refuseMixedLink(runtime: MockRuntime): never {
  return runtime.fail(
    'invalid_request',
    'a proxy link sets the server and its credentials; leave them out of the request',
  );
}

/** `host:port`, with an IPv6 address in brackets, as the daemon names a draft. */
function authority(host: string, port: number): string {
  return host.includes(':') ? `[${host}]:${port}` : `${host}:${port}`;
}

interface Definition {
  server: Pick<ProxyServer, 'host' | 'port' | 'protocol' | 'detail'>;
  credentials: ProxyCredentials | null;
  link: string | null;
}

function linkDefinition(runtime: MockRuntime, link: string): Definition {
  const { preview, credentials } = readLink(runtime, link);
  if (credentials) checkCredentials(runtime, credentials);
  const { protocol, host, port, detail } = preview;
  return { server: { host, port, protocol, detail }, credentials, link: link.trim() };
}

export function proxyHandlers(runtime: MockRuntime) {
  /** Running accounts on the proxy find out how its new settings work. */
  const settle = (id: string) =>
    runtime.schedule(800, () => {
      for (const entry of runtime.state.instances) {
        if (entry.instance.proxyId === id) reportProxyHealth(runtime, entry);
      }
    });

  const list: Handler<'proxy.list'> = () =>
    structuredClone(runtime.state.proxies.map((entry) => entry.proxy));

  const define = (params: NewProxy): Definition => {
    if (params.link != null) {
      const hasAddress = (params.host ?? '').trim() !== '' || (params.port ?? 0) !== 0;
      if (hasAddress || params.credentials != null) refuseMixedLink(runtime);
      return linkDefinition(runtime, params.link);
    }
    const host = checkHost(runtime, params.host);
    const port = checkPort(runtime, params.port);
    const credentials = params.credentials ? checkCredentials(runtime, params.credentials) : null;
    return { server: { host, port, protocol: 'socks5', detail: null }, credentials, link: null };
  };

  const create: Handler<'proxy.create'> = (params: NewProxy) => {
    const name = checkName(runtime, params.name);
    const { server, credentials, link } = define(params);
    const { host, port, protocol, detail } = server;
    const now = runtime.timestamp();
    const exit = exitFor(runtime, host);
    const entry: MockProxy = {
      proxy: {
        id: crypto.randomUUID(),
        name,
        host,
        port,
        hasCredentials: credentials !== null,
        protocol,
        detail,
        createdAt: now,
        updatedAt: now,
      },
      credentials,
      link,
      behavior: {
        exitIp: exit.exitIp,
        country: exit.country ?? 'JP',
        latencyMs: exit.latencyMs,
        reachable: !isUnreachableHost(host),
      },
    };
    runtime.state.proxies.push(entry);
    runtime.emit({ event: 'proxy.changed', data: structuredClone(entry.proxy) });
    return structuredClone(entry.proxy);
  };

  const update: Handler<'proxy.update'> = ({
    id,
    patch = {},
    credentials = 'keep',
  }: UpdateProxy) => {
    const entry = runtime.findProxy(id);
    const name = patch.name != null ? checkName(runtime, patch.name, id) : entry.proxy.name;
    const changesSocks = patch.host != null || patch.port != null || credentials !== 'keep';
    if (patch.link != null) {
      if (changesSocks) refuseMixedLink(runtime);
      const definition = linkDefinition(runtime, patch.link);
      entry.credentials = definition.credentials;
      entry.link = definition.link;
      entry.proxy = {
        ...entry.proxy,
        ...definition.server,
        name,
        hasCredentials: entry.credentials !== null,
        updatedAt: runtime.timestamp(),
      };
      entry.behavior = { ...entry.behavior, reachable: !isUnreachableHost(entry.proxy.host) };
    } else {
      const host = patch.host != null ? checkHost(runtime, patch.host) : entry.proxy.host;
      const port = patch.port != null ? checkPort(runtime, patch.port) : entry.proxy.port;
      if (credentials === 'clear') entry.credentials = null;
      else if (credentials !== 'keep') {
        entry.credentials = checkCredentials(runtime, credentials.set);
      }
      const addressChanged = host !== entry.proxy.host || port !== entry.proxy.port;
      // A new address or credentials typed in make it a SOCKS5 proxy; a rename keeps its kind.
      const isSocks = changesSocks || entry.proxy.protocol === 'socks5';
      if (isSocks) entry.link = null;
      entry.proxy = {
        ...entry.proxy,
        name,
        host,
        port,
        hasCredentials: entry.credentials !== null,
        protocol: isSocks ? 'socks5' : entry.proxy.protocol,
        detail: isSocks ? null : entry.proxy.detail,
        updatedAt: runtime.timestamp(),
      };
      if (addressChanged) {
        entry.behavior = { ...entry.behavior, reachable: !isUnreachableHost(host) };
      }
    }
    runtime.emit({ event: 'proxy.changed', data: structuredClone(entry.proxy) });
    // Running accounts switch at once; one cut off by unreadable settings is online again.
    for (const instance of runtime.state.instances) {
      const isCutOff = instance.status.state.kind === 'running' && instance.status.lastError;
      if (instance.instance.proxyId === id && isCutOff) {
        runtime.setStatus(instance, { lastError: null });
      }
    }
    settle(id);
    return structuredClone(entry.proxy);
  };

  const remove: Handler<'proxy.delete'> = ({ id }) => {
    const entry = runtime.findProxy(id);
    const users = runtime
      .sortedInstances()
      .filter((instance) => instance.instance.proxyId === id)
      .map((instance) => `claude${instance.instance.slot}`);
    if (users.length > 0) {
      runtime.fail('proxy_in_use', `the proxy is used by ${users.join(', ')}`, {
        proxy: entry.proxy.name,
        accounts: users.join(', '),
      });
    }
    runtime.state.proxies = runtime.state.proxies.filter((other) => other !== entry);
    runtime.emit({ event: 'proxy.removed', data: { id } });
    return null;
  };

  // The company's hidden proxies can be tested too; the result names no address.
  const test: Handler<'proxy.test'> = async ({ id }) => {
    runtime.findUsableProxy(id);
    await runtime.sleep(700 + Math.random() * 500);
    return checkProxy(runtime, id);
  };

  const testDraft: Handler<'proxy.testDraft'> = async (params) => {
    if (params.link != null) {
      const { preview, credentials } = readLink(runtime, params.link);
      await runtime.sleep(900 + Math.random() * 500);
      const draft = { host: preview.host, port: preview.port, credentials, link: null };
      return checkDraft(runtime, draft, authority(preview.host, preview.port));
    }
    const host = checkHost(runtime, params.host);
    checkPort(runtime, params.port);
    if (params.credentials) checkCredentials(runtime, params.credentials);
    await runtime.sleep(900 + Math.random() * 500);
    return checkDraft(runtime, { ...params, host });
  };

  const parseLink: Handler<'proxy.parseLink'> = async ({ link }) => {
    await runtime.sleep(120);
    return readLink(runtime, link).preview;
  };

  return {
    'proxy.list': list,
    'proxy.create': create,
    'proxy.update': update,
    'proxy.delete': remove,
    'proxy.test': test,
    'proxy.testDraft': testDraft,
    'proxy.parseLink': parseLink,
  };
}
