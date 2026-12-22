import { act, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { showToast, ToastRegion, toastQueue } from '@/ui/Toast';
import { ConfirmDialog } from './ConfirmDialog';
import { isDialogOpen } from './isDialogOpen';
import { useDialogOpen } from './useDialogOpen';

afterEach(() => toastQueue.clear());

function Confirm({ isOpen }: { isOpen: boolean }) {
  return (
    <ConfirmDialog
      isOpen={isOpen}
      title="要移除嗎？"
      body="無法復原。"
      confirmLabel="移除"
      onOpenChange={() => {}}
      onConfirm={() => {}}
    />
  );
}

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
    render(<Confirm isOpen />);
    expect(isDialogOpen()).toBe(true);
  });
});

describe('useDialogOpen', () => {
  it('follows a dialog as it comes and goes, whatever else shows', async () => {
    function Page({ isOpen }: { isOpen: boolean }) {
      return (
        <>
          <output>{useDialogOpen() ? '開著' : '關著'}</output>
          <Confirm isOpen={isOpen} />
          <ToastRegion />
        </>
      );
    }
    const { rerender } = render(<Page isOpen={false} />);
    act(() => {
      showToast({ title: '已複製' });
    });
    expect(screen.getByText('關著')).toBeInTheDocument();
    rerender(<Page isOpen />);
    await waitFor(() => expect(screen.getByText('開著')).toBeInTheDocument());
    rerender(<Page isOpen={false} />);
    await waitFor(() => expect(screen.getByText('關著')).toBeInTheDocument());
  });
});
