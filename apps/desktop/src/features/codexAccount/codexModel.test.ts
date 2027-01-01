import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import {
  codexCase,
  MOCK_CODEX_CASES,
  MOCK_CODEX_VERSION,
  type MockCodexCase,
} from '@/ipc/mock/codex/cases';
import type { InstanceView } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import {
  awaitsCodexSignIn,
  type CodexStage,
  codexStage,
  codexStatusOf,
  hasClaude,
  isOwnService,
} from './codexModel';
import { codexSignOut } from './codexSignOut';
import { codexStanding, codexWho, planName } from './codexText';

/** Personal, which no company manages, with its Codex in a case. */
function personal(which: MockCodexCase): InstanceView {
  const view = sampleInstance('personal');
  const codex = codexCase(which, view.status.since) ?? undefined;
  return {
    ...view,
    instance: { ...view.instance, ...(codex ? { hasClaude: true, hasCodex: true } : {}) },
    status: { ...view.status, codex },
  };
}

const STAGES: Record<MockCodexCase, CodexStage> = {
  none: 'none',
  waiting: 'waiting',
  installing: 'installing',
  installingUnmeasured: 'installing',
  installFailed: 'failed',
  settingsBroken: 'down',
  serverFailed: 'down',
  serverFailedSignIn: 'down',
  unread: 'unsure',
  signedOut: 'signedOut',
  startingSignIn: 'signedOut',
  preparingBrowser: 'signedOut',
  browserSignIn: 'signedOut',
  codeSignIn: 'signedOut',
  elsewhereSignIn: 'signedOut',
  signInFailed: 'signedOut',
  signInExpired: 'signedOut',
  signedIn: 'signedIn',
  signedInBusiness: 'signedIn',
  signedInKey: 'signedIn',
  ownService: 'signedIn',
  ownServiceDown: 'down',
  signedInNoPlan: 'signedIn',
  ended: 'ended',
  leftBehindWaiting: 'waiting',
  leftBehind: 'leftBehind',
  unknown: 'unsure',
};

describe('how an account’s Codex stands', () => {
  it.each(MOCK_CODEX_CASES)('%s', (which) => {
    expect(codexStage(personal(which))).toBe(STAGES[which]);
  });

  it('is not installed where a later installation failed, though a version is still named', () => {
    const view = personal('installFailed');
    const codex = { ...codexStatusOf(view), version: MOCK_CODEX_VERSION };
    expect(codexStage({ ...view, status: { ...view.status, codex } })).toBe('failed');
  });

  it('is Claude alone for an account from before there was a choice', () => {
    const view = sampleInstance('personal');
    expect(view.instance.hasClaude).toBeUndefined();
    expect(hasClaude(view)).toBe(true);
    expect(codexStage(view)).toBe('none');
  });

  it('is not known for one that has it and was not looked at yet', () => {
    const view = personal('signedIn');
    const unseen = { ...view, status: { ...view.status, codex: undefined } };
    expect(codexStage(unseen)).toBe('unsure');
    expect(codexStatusOf(unseen).signingIn).toBeUndefined();
  });
});

describe('Codex with an API', () => {
  const t = i18n.getFixedT('zh-TW');

  it.each([
    ['signedInKey', false],
    ['ownService', true],
    ['ownServiceDown', true],
  ] as const)('is signed in, in the same words for every one of them (%s)', (which, isOwn) => {
    const view = personal(which);
    const { signIn } = codexStatusOf(view);
    expect(isOwnService(signIn)).toBe(isOwn);
    expect(codexWho(t, signIn)).toBe('用 API 登入');
    expect(codexStanding(t, view, false).title).toBe('用 API 登入');
    expect(awaitsCodexSignIn(view)).toBe(false);
  });

  it('is signed out of only where OpenAI’s own key is what it works with', () => {
    expect(codexSignOut(t, personal('signedInKey'))).toMatchObject({
      label: '登出',
      body: '對話紀錄會留著，再用 Codex 時得重新登入。',
    });
    expect(codexSignOut(t, personal('signedIn'))).not.toBeNull();
    expect(codexSignOut(t, personal('ownService'))).toBeNull();
    expect(codexSignOut(t, personal('ownServiceDown'))).toBeNull();
  });
});

describe('an account a company manages', () => {
  const view = personal('none');
  const seat = { ...view, status: { ...view.status, monitored: true } };

  it.each([
    ['its proxy', { ...view, managed: true }],
    ['its seat', seat],
    ['its Claude Desktop’s seat', { ...view, status: { ...view.status, desktopMonitored: true } }],
  ])('can add Codex like any other, by %s', (_by, managed) => {
    expect(codexStage(managed)).toBe('none');
  });
});

describe('the name of a plan', () => {
  it.each([
    ['plus', 'ChatGPT Plus'],
    ['prolite', 'ChatGPT Pro'],
    ['self_serve_business_usage_based', 'ChatGPT Business'],
    ['enterprise_cbp_usage_based', 'ChatGPT Enterprise'],
    ['edu_plus', 'ChatGPT Edu'],
  ])('of %s is %s', (plan, name) => {
    expect(planName(plan)).toBe(name);
  });

  it('is only ChatGPT’s where this app has none for it, never the word the service uses', () => {
    expect(planName('unknown')).toBe('ChatGPT');
    expect(planName('some_new_plan')).toBe('ChatGPT');
    expect(planName('toString')).toBe('ChatGPT');
  });
});
