import { describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import type { Notice } from '@/ipc/types';
import { dueNoticeToast } from './dueNotice';

const t = i18n.getFixedT('zh-TW');

const notice = (stage: string, params: Record<string, string> = {}): Notice => ({
  code: 'crew_ask_due',
  instance: null,
  params: {
    stage,
    project: 'g1',
    goal: 'o1',
    ask: 'k1',
    title: '登入頁改版',
    question: '舊的資料表可以刪嗎？',
    ...params,
  },
});

describe('a question near its due time', () => {
  it('says which goal asks what, and opens that goal', () => {
    const open = vi.fn();
    const toast = dueNoticeToast(notice('soon'), t, open);
    expect(toast?.title).toBe('「登入頁改版」的問題快到期限了');
    expect(toast?.description).toBe('舊的資料表可以刪嗎？');
    toast?.action?.onAction();
    expect(open).toHaveBeenCalledWith('g1', 'o1');
    expect(dueNoticeToast(notice('overdue'), t, open)?.title).toBe('「登入頁改版」的問題已過期限');
  });

  it('names an untitled goal as such and is only about due questions', () => {
    const toast = dueNoticeToast(notice('soon', { title: '' }), t, vi.fn());
    expect(toast?.title).toBe('「未命名的目標」的問題快到期限了');
    const other = { code: 'something_else', instance: null } as unknown as Notice;
    expect(dueNoticeToast(other, t, vi.fn())).toBeNull();
  });
});
