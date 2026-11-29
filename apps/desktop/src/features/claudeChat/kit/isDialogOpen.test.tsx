import { act, render } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { showToast, ToastRegion, toastQueue } from '@/ui/Toast';
import { ConfirmDialog } from './ConfirmDialog';
import { isDialogOpen } from './isDialogOpen';

afterEach(() => toastQueue.clear());

describe('isDialogOpen', () => {
  it('is not held by a notification on screen', () => {
    render(<ToastRegion />);
    act(() => {
      showToast({ title: '無法加入檔案', tone: 'warn' });
    });
    expect(document.querySelector('[role="alertdialog"]')).not.toBeNull();
    expect(isDialogOpen()).toBe(false);
  });

  it('is held by a dialog, with or without a notification beside it', () => {
    render(<ToastRegion />);
    act(() => {
      showToast({ title: '已複製' });
    });
    render(
      <ConfirmDialog
        isOpen
        title="要移除嗎？"
        body="無法復原。"
        confirmLabel="移除"
        onOpenChange={() => {}}
        onConfirm={() => {}}
      />,
    );
    expect(isDialogOpen()).toBe(true);
  });
});
