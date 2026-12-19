import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { ChatItem } from '../chatModel';
import { handoverSummary, MAX_SUMMARY_CHARS } from './handoverSummary';

const t = i18n.getFixedT('en');

const user = (id: string, text: string): ChatItem => ({ kind: 'user', id, text, images: [] });
const reply = (id: string, text: string): ChatItem => ({ kind: 'assistant', id, text });

describe('handoverSummary', () => {
  it('holds the first request and the latest messages, each once', () => {
    const items = [user('u1', 'Fix the login page'), reply('a1', 'Fixed.'), user('u2', 'Thanks')];
    expect(handoverSummary(items, true, t)).toBe(
      [
        'Let’s continue an earlier conversation. Here is a summary of it:',
        'First request:\nFix the login page',
        'Recent messages:\nClaude: Fixed.\nMe: Thanks',
      ].join('\n\n'),
    );
  });

  it('leaves the first request out while older messages are not at hand', () => {
    const summary = handoverSummary([user('u9', 'Later'), reply('a9', 'Sure')], false, t);
    expect(summary).not.toContain('First request:');
    expect(summary).toContain('Me: Later\nClaude: Sure');
  });

  it('cuts long messages short and stays within its limit, newest kept', () => {
    const long = 'x'.repeat(5000);
    const items = Array.from({ length: 30 }, (_, index) =>
      index % 2 === 0
        ? user(`u${index}`, `${index} ${long}`)
        : reply(`a${index}`, `${index} ${long}`),
    );
    const summary = handoverSummary(items, true, t);
    expect([...summary].length).toBeLessThanOrEqual(MAX_SUMMARY_CHARS);
    expect(summary).toContain('First request:\n0 xxx');
    expect(summary).toContain('Claude: 29 xxx');
    expect(summary).not.toContain('Me: 20 ');
    expect(summary).toContain('…');
  });

  it('skips what sub-sessions reported and empty replies', () => {
    const items: ChatItem[] = [
      user('u1', 'Start'),
      { kind: 'user', id: 'r1', text: 'Report from a sub-session', images: [], isReport: true },
      reply('a1', '   '),
    ];
    expect(handoverSummary(items, true, t)).not.toContain('Report from');
  });
});
