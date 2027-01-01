import { describe, expect, it } from 'vitest';
import { addressProblem, keyProblem, readAddress } from './apiKey';

describe('keyProblem', () => {
  it.each([
    ['made-up-key', null],
    ['  made-up-key\n', null],
    ['k'.repeat(512), null],
    ['', 'empty'],
    [' \n ', 'empty'],
    ['made up key', 'spaces'],
    ['made\nup', 'spaces'],
    ['made-up-鑰匙', 'characters'],
    ['made\u0007up', 'characters'],
    ['k'.repeat(513), 'tooLong'],
  ])('reads %j as %s', (key, problem) => {
    expect(keyProblem(key)).toBe(problem);
  });
});

describe('readAddress', () => {
  it('goes straight to Google where nothing is filled in', () => {
    expect(readAddress('  ')).toBeNull();
    expect(addressProblem('')).toBeNull();
  });

  it.each([
    ['https://gateway.example.com', 'https://gateway.example.com', 'gateway.example.com'],
    ['https://gateway.example.com/', 'https://gateway.example.com', 'gateway.example.com'],
    [
      'https://gateway.example.com/gemini/',
      'https://gateway.example.com/gemini',
      'gateway.example.com',
    ],
    [
      ' https://gateway.example.com:8443 ',
      'https://gateway.example.com:8443',
      'gateway.example.com:8443',
    ],
    ['http://127.0.0.1:8080', 'http://127.0.0.1:8080', '127.0.0.1:8080'],
    ['http://localhost:8080/v1', 'http://localhost:8080/v1', 'localhost:8080'],
    ['http://[::1]:8080', 'http://[::1]:8080', '[::1]:8080'],
    ['HTTPS://Gateway.example.com/V1', 'https://Gateway.example.com/V1', 'gateway.example.com'],
  ])('takes %j', (text, url, host) => {
    expect(readAddress(text)).toEqual({ url, host });
  });

  it.each([
    ['gateway.example.com', 'notAddress'],
    ['ftp://gateway.example.com', 'notAddress'],
    ['https://', 'notAddress'],
    ['http://gateway.example.com', 'notSecure'],
    ['http://localhost.example.com', 'notSecure'],
    ['https://me@gateway.example.com', 'extra'],
    ['https://me:secret@gateway.example.com', 'extra'],
    ['https://gateway.example.com/?key=1', 'extra'],
    ['https://gateway.example.com/#top', 'extra'],
    [`https://gateway.example.com/${'a'.repeat(2048)}`, 'tooLong'],
  ])('turns %j down as %s', (text, problem) => {
    expect(addressProblem(text)).toBe(problem);
  });
});
