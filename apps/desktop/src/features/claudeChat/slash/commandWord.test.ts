import { describe, expect, it } from 'vitest';
import {
  commandWordAt,
  isCommand,
  withCommand,
  withCommandStart,
  withoutCommandStart,
} from './commandWord';

describe('isCommand', () => {
  it('is a name behind the `/` a message starts with, and never a path', () => {
    expect(isCommand('/compact')).toBe(true);
    expect(isCommand('/compact now')).toBe(true);
    expect(isCommand('/tmp/a.log is full')).toBe(false);
    expect(isCommand('look at /compact')).toBe(false);
  });
});

describe('commandWordAt', () => {
  it('is the word after a leading `/` while the caret is in it, and nothing elsewhere', () => {
    expect(commandWordAt('/', 1)).toBe('');
    expect(commandWordAt('/comp', 5)).toBe('comp');
    expect(commandWordAt('/comp look at this', 3)).toBe('comp');
    expect(commandWordAt('/ look at this', 1)).toBe('');
    expect(commandWordAt('/comp look at this', 9)).toBeNull();
    expect(commandWordAt('/comp', 0)).toBeNull();
    expect(commandWordAt('/comp', null)).toBeNull();
    expect(commandWordAt('look /comp', 10)).toBeNull();
    expect(commandWordAt('', 0)).toBeNull();
  });
});

describe('withCommand', () => {
  it('puts the command in place of the word and leaves the words after it', () => {
    expect(withCommand('/com', 'compact')).toEqual({ text: '/compact ', caret: 9 });
    expect(withCommand('/com look at this', 'compact')).toEqual({
      text: '/compact look at this',
      caret: 9,
    });
    expect(withCommand('/com\nline two', 'compact').text).toBe('/compact\nline two');
  });
});

describe('withCommandStart and withoutCommandStart', () => {
  it('puts a `/` ahead of what is typed, the caret after it, and takes it away again', () => {
    expect(withCommandStart('')).toEqual({ text: '/', caret: 1 });
    const started = withCommandStart('look at this');
    expect(started).toEqual({ text: '/ look at this', caret: 1 });
    expect(withoutCommandStart(started.text)).toEqual({ text: 'look at this', caret: 12 });
  });

  it('adds no second `/` to a command, but one ahead of a path', () => {
    expect(withCommandStart('/compact now')).toEqual({ text: '/compact now', caret: 1 });
    expect(withCommandStart('/tmp/a.log is full').text).toBe('/ /tmp/a.log is full');
  });

  it('leaves a `/` with a name, or with no words behind it', () => {
    expect(withoutCommandStart('/comp look')).toBeNull();
    expect(withoutCommandStart('/')).toBeNull();
    expect(withoutCommandStart('/ ')).toBeNull();
  });
});
