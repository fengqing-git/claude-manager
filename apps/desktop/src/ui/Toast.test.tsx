import { afterEach, describe, expect, it } from 'vitest';
import { showToast, toastQueue } from './Toast';

afterEach(() => toastQueue.clear());

describe('showToast', () => {
  it('shows the same words once, however often they come', () => {
    const error = { title: '要求的內容不正確', description: '請檢查輸入的內容後再試一次。' };
    showToast({ ...error, tone: 'error' });
    showToast({ ...error, tone: 'error' });
    const last = showToast({ ...error, tone: 'error' });
    expect(toastQueue.visibleToasts.map((toast) => toast.key)).toEqual([last]);
  });

  it('keeps different notifications side by side', () => {
    showToast({ title: '已複製' });
    showToast({ title: '已複製', tone: 'success' });
    showToast({ title: '已刪除等待中的訊息' });
    expect(toastQueue.visibleToasts).toHaveLength(3);
  });
});
