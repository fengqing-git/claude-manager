import { describe, expect, it } from 'vitest';
import { nameFromHost, parseSshCommand } from './parseSshCommand';

describe('reading a pasted ssh command', () => {
  it('reads the usual forms', () => {
    expect(parseSshCommand('ssh -p 2222 deploy@example.com')).toEqual({
      host: 'example.com',
      port: 2222,
      user: 'deploy',
    });
    expect(parseSshCommand('ssh deploy@example.com')).toEqual({
      host: 'example.com',
      user: 'deploy',
    });
    expect(parseSshCommand('  $ ssh example.com  ')).toEqual({ host: 'example.com' });
  });

  it('takes options before or after the destination, grouped or apart', () => {
    expect(parseSshCommand('ssh deploy@example.com -p 2222')).toMatchObject({ port: 2222 });
    expect(parseSshCommand('ssh -vvp2222 deploy@example.com')).toMatchObject({ port: 2222 });
    expect(parseSshCommand('ssh -l ops -i ~/.ssh/id_ed25519 example.com')).toEqual({
      host: 'example.com',
      user: 'ops',
    });
    expect(parseSshCommand('ssh -o Port=2200 -oUser=ci build.example.com')).toEqual({
      host: 'build.example.com',
      port: 2200,
      user: 'ci',
    });
  });

  it('stops at the remote command', () => {
    expect(parseSshCommand('ssh deploy@example.com uptime -p 1')).toEqual({
      host: 'example.com',
      user: 'deploy',
    });
  });

  it('reads user@host:port and ssh:// URLs, IPv6 in brackets', () => {
    expect(parseSshCommand('deploy@example.com:2222')).toEqual({
      host: 'example.com',
      port: 2222,
      user: 'deploy',
    });
    expect(parseSshCommand('ssh://root@[2001:db8::1]:2200')).toEqual({
      host: '2001:db8::1',
      port: 2200,
      user: 'root',
    });
    expect(parseSshCommand('ssh -p 22 admin@192.168.1.10')).toEqual({
      host: '192.168.1.10',
      port: 22,
      user: 'admin',
    });
  });

  it('refuses what names no server, so half-typed text fills nothing', () => {
    expect(parseSshCommand('')).toBeNull();
    expect(parseSshCommand('example')).toBeNull();
    expect(parseSshCommand('ssh')).toBeNull();
    expect(parseSshCommand('ssh -p')).toBeNull();
    expect(parseSshCommand('ssh -p 99999 example.com')).toBeNull();
    expect(parseSshCommand('deploy@exa mple.com')).toBeNull();
    expect(parseSshCommand('@example.com')).toBeNull();
    expect(parseSshCommand('ssh "unterminated')).toBeNull();
  });

  it('names a server after its host', () => {
    expect(nameFromHost('build.example.com')).toBe('build');
    expect(nameFromHost('10.0.1.12')).toBe('10.0.1.12');
    expect(nameFromHost('2001:db8::1')).toBe('2001-db8--1');
  });
});
