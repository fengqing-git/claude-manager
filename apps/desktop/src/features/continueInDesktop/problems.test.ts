import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { apiError } from '@/ipc/errors';
import type { MoveProblem } from './moves';
import { problemText, readProblem } from './problems';

const refused = (...error: Parameters<typeof apiError>): MoveProblem => ({
  kind: 'refused',
  error: apiError(...error),
});
const nameOf = (problem: MoveProblem) => readProblem(problem).name;

async function textOf(problem: MoveProblem) {
  await i18n.changeLanguage('zh-CN');
  return problemText(problem, i18n.t, (error) => describeError(error, 'zh-CN'));
}

describe('why a conversation did not go to Claude Desktop', () => {
  it('is Claude Desktop’s own answer', async () => {
    expect(await textOf({ kind: 'answer', answer: 'notSignedIn' })).toEqual({
      title: '桌面版连不上网络，或还没有登录',
      hint: '请在桌面版里确认网络正常、已经登录，再重试一次。这段对话还在这里。',
    });
    expect(await textOf({ kind: 'answer', answer: 'signInExpired' })).toMatchObject({
      title: '桌面版需要登录',
    });
  });

  it('is where the conversation is open', async () => {
    const inUse = (params: Record<string, string>) =>
      refused('conversation_in_use', 'open', params);
    expect(nameOf(inUse({ place: 'thisComputer' }))).toBe('thisComputer');
    expect(await textOf(inUse({ place: 'account', name: 'Personal' }))).toMatchObject({
      title: '这段对话正在“Personal”里打开',
    });
    // It was to end here, and did not.
    expect(nameOf(inUse({ place: 'linux' }))).toBe('running');
    expect(nameOf(inUse({ place: 'desktop' }))).toBe('running');
    expect(nameOf(refused('guest_unreachable', 'no answer', { place: 'account' }))).toBe('unsure');
  });

  it('is that the background service just started', async () => {
    expect(await textOf(refused('busy', 'Claude Manager is starting'))).toEqual({
      title: 'Claude Manager 还在启动',
      hint: '请等几秒，再重试一次。这段对话还在这里。',
    });
  });

  it('is who the conversation belongs to', () => {
    expect(nameOf(refused('invalid_request', 'a crew runs it', { reason: 'crew' }))).toBe('crew');
    expect(nameOf(refused('invalid_request', 'a plugin runs it', { reason: 'plugin' }))).toBe(
      'plugin',
    );
  });

  it('is in the error catalog’s words otherwise, under what it kept from happening', async () => {
    const error = apiError('guest_unreachable', 'no answer from Linux');
    expect(readProblem({ kind: 'refused', error })).toEqual({ name: null, title: 'other', error });
    const other = await textOf({ kind: 'refused', error });
    const catalog = describeError(error, 'zh-CN');
    expect(other.title).toBe('没能把这段对话交给桌面版');
    expect(other.hint).toContain(catalog.title);
    const opening = await textOf({ kind: 'opening', error });
    expect(opening.title).toBe('桌面版没能打开，这段对话还在这里');
  });

  it('offers another try only where one can help', () => {
    const canRetry = (problem: MoveProblem) => {
      const read = readProblem(problem);
      return read.name !== null && read.canRetry;
    };
    expect(canRetry({ kind: 'answer', answer: 'signInExpired' })).toBe(true);
    expect(canRetry({ kind: 'answer', answer: 'closed' })).toBe(true);
    // It may well be open there already, or the person said no there.
    expect(canRetry({ kind: 'answer', answer: 'silent' })).toBe(false);
    expect(canRetry({ kind: 'answer', answer: 'declined' })).toBe(false);
    expect(canRetry(refused('invalid_request', 'a crew runs it', { reason: 'crew' }))).toBe(false);
  });
});
