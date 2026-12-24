import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import plugin from '../../../../guest/claude-gui/plugin/hooks/sessions.ts?raw';
import type { ToolItem } from '../chatModel';
import { splitStretches } from '../runs/stretches';
import { innerTitle, singleDetail, stretchDetail, stretchTitle } from '../runs/stretchWords';
import { subSessionCallPhrases, subSessionCallTitle, subSessionMessage } from './subSessionCalls';

const t = i18n.t.bind(i18n);
let calls = 0;

function call(
  name: string,
  input: object,
  output = '',
  state: ToolItem['state'] = 'done',
): ToolItem {
  calls += 1;
  return { kind: 'tool', id: `call-${calls}`, tool: `mcp__cm__${name}`, input, output, state };
}

const started = (title: string) =>
  call('start_session', { title }, `Started the sub-session "${title}" (id s-1) in /Users/me/app.`);

function line(...tools: ToolItem[]) {
  const [first, ...others] = splitStretches(tools);
  if (first?.kind !== 'stretch' || others.length > 0) throw new Error('not one line');
  return first;
}

describe('calls of the sub-session tools', () => {
  beforeAll(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('reads each answer as the plugin words it', () => {
    const answers = /`((?:Started|The person chose|Sent to|Queued for) [^`]*)`/g;
    const told = [...plugin.matchAll(answers)].map(([, sentence = '']) => {
      const answer = sentence.replace(/\$\{[^}]*\}/g, 'Fix "login"');
      const isMessage = /^(?:Sent|Queued)/.test(answer);
      const item = call(isMessage ? 'send_to_session' : 'start_session', {}, answer);
      return subSessionCallTitle(item, false, t);
    });
    expect(told).toEqual([
      '開了子對話「Fix "login"」',
      '已略過子對話「Fix "login"」',
      '給子對話「Fix "login"」傳了一句話',
      '留言給子對話「Fix "login"」',
    ]);
  });

  it('counts several by what they came to, their names left to each', () => {
    const skipped = 'The person chose Skip: the sub-session "Tests" was not started. Do not';
    const several = [started('Login'), call('start_session', {}, skipped), started('Docs')];
    expect(subSessionCallPhrases(several, t)).toEqual([
      { text: '開了一段子對話', count: 2 },
      { text: '已略過一段子對話', count: 1 },
    ]);
    const running = call('start_session', { title: 'Docs' }, '', 'running');
    expect(subSessionCallPhrases([running], t)).toEqual([{ text: '正在開一段子對話', count: 1 }]);
    expect(subSessionCallPhrases([call('update_plan', {})], t)).toBeNull();
  });

  it('has the first line of a message, and nothing of the other calls', () => {
    const input = { session: 's-1', message: '\nGo on with the settings page\nThanks' };
    expect(subSessionMessage(call('send_to_session', input))).toBe('Go on with the settings page');
    expect(subSessionMessage(started('Login'))).toBeNull();
  });

  it('shares one line that says what came of them, by name only inside', () => {
    const both = line(started('Login'), started('Docs'));
    expect(stretchTitle(both, t)).toBe('開了一段子對話');
    expect(innerTitle(both, 1, t)).toBe('開了子對話「Docs」');
    const next = line(started('Login'), call('start_session', { title: 'Docs' }, '', 'running'));
    expect(stretchDetail(next, t).text).toBe('正在開子對話「Docs」');
  });

  it('shows neither an id nor what was answered to Claude beside its words', () => {
    const input = { session: 's-1', message: 'Go on with the settings page' };
    const sent = line(call('send_to_session', input, 'Sent to "Login". Its reply comes back'));
    expect(singleDetail(sent, '給子對話「Login」傳了一句話', t).text).toBe(input.message);
    const listed = 'Open sub-sessions of this conversation:\n- s-1: "Login" — working';
    const looks = line(call('list_sessions', {}, listed), call('list_sessions', {}, listed));
    expect(stretchTitle(looks, t)).toBe('看了子對話的進度');
    expect(stretchDetail(looks, t).text).toBe('');
  });
});
