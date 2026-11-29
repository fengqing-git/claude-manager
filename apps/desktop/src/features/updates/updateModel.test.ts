import { describe, expect, it } from 'vitest';
import type { UpdateStatus } from '@/ipc/types';
import { parseNotes } from './ReleaseNotes';
import { checkFailureKey, checkFailureOf, downloadPercent, stepOf } from './useAppUpdate';

const latest = { version: '0.2.0', notes: '', publishedAt: '2026-10-20T00:00:00Z', size: 100 };

function status(patch: Partial<UpdateStatus>): UpdateStatus {
  return { current: '0.1.0', required: false, state: { kind: 'idle' }, ...patch };
}

describe('an app update', () => {
  it('is a step the buttons can follow', () => {
    expect(stepOf(undefined)).toBe('none');
    expect(stepOf(status({}))).toBe('none');
    expect(stepOf(status({ latest }))).toBe('available');
    expect(stepOf(status({ latest, state: { kind: 'checking' } }))).toBe('checking');
    expect(stepOf(status({ latest, state: { kind: 'ready' } }))).toBe('ready');
    const error = { code: 'update_invalid' as const, message: 'bad' };
    expect(stepOf(status({ latest, state: { kind: 'failed', error } }))).toBe('failed');
    // A failed check without a newer version leaves nothing to update.
    expect(stepOf(status({ state: { kind: 'failed', error } }))).toBe('none');
  });

  it('tells a failed check from a failed download', () => {
    const error = {
      code: 'update_failed' as const,
      message: 'the update failed',
      params: { stage: 'check', reason: 'rate_limited' },
    };
    expect(checkFailureOf(status({ state: { kind: 'failed', error } }))).toBe(error);
    expect(checkFailureOf(status({ latest, state: { kind: 'failed', error } }))).toBeNull();
    expect(checkFailureOf(status({}))).toBeNull();
    expect(checkFailureKey(error)).toBe('appUpdate.checkFailedReason.rateLimited');
    const reason = (value: string) => ({ ...error, params: { stage: 'check', reason: value } });
    expect(checkFailureKey(reason('unreachable'))).toBe('appUpdate.checkFailedReason.unreachable');
    expect(checkFailureKey(reason('not_published'))).toBe(
      'appUpdate.checkFailedReason.notPublished',
    );
    expect(checkFailureKey(reason('invalid'))).toBe('appUpdate.checkFailedReason.other');
    expect(checkFailureKey({ code: 'update_invalid', message: 'bad' })).toBe(
      'appUpdate.checkFailedReason.other',
    );
  });

  it('downloads in whole percents', () => {
    const downloading = (received: number, total: number) =>
      status({ latest, state: { kind: 'downloading', received, total } });
    expect(downloadPercent(downloading(33, 100))).toBe(33);
    expect(downloadPercent(downloading(2, 3))).toBe(67);
    expect(downloadPercent(downloading(5, 0))).toBeNull();
    expect(downloadPercent(status({ latest }))).toBeNull();
  });

  it('reads release notes as paragraphs and lists, never markup', () => {
    expect(parseNotes('Faster.\n\n- One\n* Two\n1. Three\n<b>bold</b>')).toEqual([
      { kind: 'paragraph', text: 'Faster.' },
      { kind: 'list', items: ['One', 'Two', 'Three'] },
      { kind: 'paragraph', text: '<b>bold</b>' },
    ]);
    expect(parseNotes('  \n')).toEqual([]);
  });
});
