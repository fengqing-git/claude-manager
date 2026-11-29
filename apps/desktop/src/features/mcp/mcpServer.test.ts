import { describe, expect, it } from 'vitest';
import { initialMcpServers } from '@/ipc/mock/mcp';
import type { McpServer } from '@/ipc/types';
import {
  commandLine,
  describeTransport,
  groupServers,
  hasProblem,
  isEnabledFor,
  pluginMarketplace,
  projectPath,
  routeOfUrl,
  shortPath,
  sortServers,
  splitArguments,
  vmSource,
} from './mcpServer';

describe('splitArguments', () => {
  it('splits on spaces and keeps quoted spaces together', () => {
    expect(splitArguments('  -y  chrome-devtools-mcp@latest ')).toEqual([
      '-y',
      'chrome-devtools-mcp@latest',
    ]);
    expect(splitArguments(`--root "My Projects/app" --name 'it"s'`)).toEqual([
      '--root',
      'My Projects/app',
      '--name',
      'it"s',
    ]);
    expect(splitArguments('--empty ""')).toEqual(['--empty', '']);
    expect(splitArguments('')).toEqual([]);
  });

  it('leaves backslashes alone, so Windows paths need no escaping', () => {
    expect(splitArguments('C:\\Tools\\server.js --flag')).toEqual([
      'C:\\Tools\\server.js',
      '--flag',
    ]);
  });

  it('refuses a quote left open', () => {
    expect(splitArguments('--root "My Projects')).toBeNull();
  });

  it('reads back what commandLine writes', () => {
    const args = ['-y', 'with space', 'say "hi"', ''];
    const line = commandLine('npx', args);
    expect(line).toBe(`npx -y "with space" 'say "hi"' ""`);
    expect(splitArguments(line)).toEqual(['npx', ...args]);
  });
});

describe('describeTransport', () => {
  it('shows the home folder as ~ and only the names of secrets', () => {
    const unity = initialMcpServers().find((server) => server.name === 'unity');
    if (!unity) throw new Error('no unity server');
    const view = describeTransport(unity.transport);
    expect(view.kind).toBe('stdio');
    expect(view.target).toMatch(/^node ~\/Developer\/space-rally\//);
    expect(view.secretNames).toEqual(['UNITY_PORT']);

    expect(
      describeTransport({ sse: { url: 'http://box.local/sse', headerNames: ['X-Key'] } }),
    ).toEqual({ kind: 'sse', target: 'http://box.local/sse', secretNames: ['X-Key'] });
  });
});

describe('sortServers', () => {
  it('puts problems first, then Claude Code’s servers, then the ones added here', () => {
    const server = (name: string, source: McpServer['source'], problem?: string): McpServer => ({
      id: name,
      name,
      source,
      transport: { http: { url: 'https://example.com', headerNames: [] } },
      route: 'direct',
      disabledFor: [],
      ...(problem ? { problem } : {}),
    });
    const sorted = sortServers([
      server('zeta', 'manual'),
      server('beta', { claudeProject: { path: '/Users/me/app' } }),
      server('alpha', 'manual', 'broken'),
      server('gamma', 'claudeUser'),
      server('delta', 'claudeUser'),
    ]);
    expect(sorted.map((entry) => entry.name)).toEqual(['alpha', 'delta', 'gamma', 'beta', 'zeta']);
  });
});

describe('VM server ownership', () => {
  const server: McpServer = {
    id: 'vm:owner:project:tools',
    name: 'tools',
    source: { vm: { instance: 'owner', scope: 'project', path: '/home/claude/work' } },
    transport: { http: { url: 'https://example.com', headerNames: [] } },
    route: 'inVm',
    disabledFor: [],
  };

  it('limits enabled access to its source account even with an empty disabled list', () => {
    expect(isEnabledFor(server, 'owner')).toBe(true);
    expect(isEnabledFor(server, 'another-account')).toBe(false);
    expect(isEnabledFor({ ...server, disabledFor: ['owner'] }, 'owner')).toBe(false);
    expect(projectPath(server)).toBe('/home/claude/work');
    expect(vmSource(server)?.scope).toBe('project');
  });

  it('sorts same-named VM entries consistently by their source identity', () => {
    const other = { ...server, id: 'vm:other:project:tools' };
    expect(sortServers([server, other]).map((entry) => entry.id)).toEqual(
      sortServers([other, server]).map((entry) => entry.id),
    );
  });

  it('keeps a stale entry in its place: out of date is not a problem', () => {
    const stale = {
      ...server,
      id: 'vm:owner:user:stale',
      name: 'stale',
      problem: 'This VM MCP entry could not be refreshed; showing its last known settings.',
      isStale: true,
    };
    const broken = {
      ...server,
      id: 'vm:owner:user:broken',
      name: 'broken',
      problem: 'unsupported',
    };
    const host: McpServer = { ...server, id: 'manual:web', name: 'web', source: 'manual' };
    expect(hasProblem(stale)).toBe(false);
    expect(hasProblem(broken)).toBe(true);
    expect(sortServers([stale, host, broken]).map((entry) => entry.name)).toEqual([
      'broken',
      'web',
      'stale',
    ]);
  });
});

// The same cases as the daemon's own tests in crates/cm-daemon/src/mcp/route.rs.
describe('routeOfUrl', () => {
  it('relays this computer and its local network through Claude Manager', () => {
    for (const url of [
      'http://localhost:3845/mcp',
      'http://LOCALHOST./sse',
      'http://unity.localhost:8080',
      'http://127.0.0.1:9222',
      'http://127.1:9222',
      'http://0x7f000001/',
      'http://0.0.0.0:6274',
      'http://10.1.2.3/',
      'http://172.20.0.5/',
      'http://192.168.1.10:8000/mcp',
      'http://169.254.1.1/',
      'http://100.101.102.103/',
      'http://[::1]:3000/',
      'http://[::]:3000/',
      'http://[fd12::1]/',
      'http://[fe80::1]/',
      'http://[::ffff:192.168.1.2]/',
      'http://nas.local:5000/',
      'http://router.lan/',
      'http://printer.home.arpa/',
      'http://build.internal/',
      'http://devbox:7000/mcp',
    ]) {
      expect(routeOfUrl(url), url).toBe('forwarded');
    }
  });

  it('lets accounts reach the internet themselves', () => {
    for (const url of [
      'https://mcp.example.com/mcp',
      'https://api.githubcopilot.com/mcp/',
      'http://8.8.8.8/',
      'http://100.128.0.1/',
      'http://172.32.0.1/',
      'http://[2001:db8::1]/',
      'http://[::ffff:8.8.8.8]/',
      'https://local.example.com/',
      'https://localhost.example.com/',
    ]) {
      expect(routeOfUrl(url), url).toBe('direct');
    }
  });

  it('says nothing until the text is an http or https URL', () => {
    expect(routeOfUrl('')).toBeNull();
    expect(routeOfUrl('mcp.example.com')).toBeNull();
    expect(routeOfUrl('ftp://localhost/')).toBeNull();
  });
});

describe('short sources for the list', () => {
  it('keeps a path to one line: home as ~, its first part and last two', () => {
    expect(
      shortPath('/home/luke/.claude/plugins/marketplaces/official/external_plugins/discord'),
    ).toBe('~/…/external_plugins/discord');
    expect(shortPath('/Users/me/Developer/app')).toBe('~/Developer/app');
    expect(shortPath('/srv/projects/client/api/server')).toBe('/srv/…/api/server');
  });

  it('names the marketplace of a plugin’s server', () => {
    expect(
      pluginMarketplace('/home/luke/.claude/plugins/marketplaces/claude-plugins-official/x/y'),
    ).toBe('claude-plugins-official');
    expect(pluginMarketplace('/home/luke/work')).toBeNull();
    expect(pluginMarketplace(null)).toBeNull();
  });

  it('keeps this computer’s servers apart and groups the rest by account, in account order', () => {
    const vm = (instance: string, name: string) =>
      ({
        id: `vm:${instance}:user:${name}`,
        name,
        source: { vm: { instance, scope: 'user', path: null } },
      }) as McpServer;
    const host = { id: 'claudeUser:a', name: 'a', source: 'claudeUser' } as McpServer;
    const accounts = [
      { instance: { id: 'b' } },
      { instance: { id: 'a' } },
      { instance: { id: 'c' } },
    ];
    const groups = groupServers([vm('a', 'x'), host, vm('b', 'y'), vm('gone', 'z')], accounts);
    expect(groups.host).toEqual([host]);
    expect(
      groups.byAccount.map((group) => [group.account.instance.id, group.servers.length]),
    ).toEqual([
      ['b', 1],
      ['a', 1],
    ]);
  });
});
