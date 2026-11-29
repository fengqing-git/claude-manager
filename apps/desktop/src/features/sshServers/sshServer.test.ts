import { describe, expect, it } from 'vitest';
import type { SshServer, SshServerActivity, SshTestResult } from '@/ipc/types';
import {
  algorithmLabel,
  isValidSshName,
  isValidSshUser,
  matchesQuery,
  pendingHostKey,
  serverState,
  softwareOf,
  sshAddress,
  sshCommand,
} from './sshServer';

const server: SshServer = {
  id: 'one',
  name: 'prod-web',
  host: 'web.example.com',
  port: 22,
  user: 'deploy',
  auth: { kind: 'password' },
  route: { kind: 'direct' },
  hostKey: { algorithm: 'ssh-ed25519', fingerprint: 'SHA256:abc' },
  note: 'Nginx in front of the shop',
  accounts: [],
  createdAt: '2026-11-16T00:00:00Z',
  updatedAt: '2026-11-16T00:00:00Z',
};

const idle: SshServerActivity = {
  server: 'one',
  connections: 0,
  jobs: 0,
  transfers: 0,
  terminals: 0,
  forwards: [],
  lastUsedAt: null,
};

const presented = {
  algorithm: 'ssh-ed25519',
  fingerprint: 'SHA256:new',
  key: 'ssh-ed25519 AAAA',
  status: 'changed' as const,
};

function result(patch: Partial<SshTestResult>): SshTestResult {
  return {
    isOk: false,
    hostKey: null,
    latencyMs: null,
    serverVersion: null,
    system: null,
    error: null,
    ...patch,
  };
}

describe('SSH servers', () => {
  it('copy as an ssh command, leaving out the usual port', () => {
    expect(sshCommand(server)).toBe('ssh deploy@web.example.com');
    expect(sshCommand({ ...server, port: 2222 })).toBe('ssh -p 2222 deploy@web.example.com');
    expect(sshAddress({ ...server, host: '2001:db8::1' })).toBe('deploy@[2001:db8::1]:22');
  });

  it('follow the daemon’s rules for names and users', () => {
    expect(isValidSshName('prod-web.1_a')).toBe(true);
    expect(isValidSshName('prod web')).toBe(false);
    expect(isValidSshName('')).toBe(false);
    expect(isValidSshName('x'.repeat(65))).toBe(false);
    expect(isValidSshUser('deploy')).toBe(true);
    expect(isValidSshUser('de ploy')).toBe(false);
    expect(isValidSshUser('')).toBe(false);
  });

  it('are found by name, address or note', () => {
    expect(matchesQuery(server, 'PROD')).toBe(true);
    expect(matchesQuery(server, 'deploy@web')).toBe(true);
    expect(matchesQuery(server, 'nginx')).toBe(true);
    expect(matchesQuery(server, 'postgres')).toBe(false);
    expect(matchesQuery(server, '  ')).toBe(true);
  });

  it('say whether they are in use, or wait for their host key', () => {
    expect(serverState(server, undefined, undefined)).toBe('idle');
    expect(serverState(server, { ...idle, jobs: 1 }, undefined)).toBe('connected');
    expect(serverState({ ...server, hostKey: null }, { ...idle, jobs: 1 }, undefined)).toBe(
      'untrusted',
    );
    expect(serverState(server, undefined, result({ hostKey: presented }))).toBe('changed');
  });

  it('ask about a host key until the person accepted it or a sign-in worked', () => {
    expect(pendingHostKey(result({ hostKey: presented }), null)).toBe(presented);
    expect(pendingHostKey(result({ hostKey: presented }), presented.key)).toBeNull();
    expect(
      pendingHostKey(result({ hostKey: { ...presented, status: 'trusted' } }), null),
    ).toBeNull();
    expect(pendingHostKey(result({ isOk: true, hostKey: presented }), null)).toBeNull();
  });

  it('name software and key kinds the way people read them', () => {
    expect(softwareOf('SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13.5')).toBe('OpenSSH 9.6');
    expect(softwareOf('SSH-2.0-dropbear_2022.83')).toBe('dropbear 2022.83');
    expect(softwareOf(null)).toBeNull();
    expect(algorithmLabel('ssh-ed25519')).toBe('ED25519');
    expect(algorithmLabel('ecdsa-sha2-nistp256')).toBe('ECDSA P-256');
    expect(algorithmLabel('rsa-sha2-512')).toBe('RSA');
  });
});
