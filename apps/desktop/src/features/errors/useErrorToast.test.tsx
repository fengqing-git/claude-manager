import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useErrorToast } from './useErrorToast';

const shownElsewhere = new DaemonError(
  apiError('busy', 'Google Chrome is already open for this account', {
    account: '1',
    reason: 'open_elsewhere',
    app: 'chrome',
  }),
);
const busy = new DaemonError(apiError('busy', 'the account is busy'));

function Actions() {
  const showError = useErrorToast();
  return (
    <>
      <button type="button" onClick={() => showError(shownElsewhere)}>
        elsewhere
      </button>
      <button type="button" onClick={() => showError(busy)}>
        busy
      </button>
    </>
  );
}

afterEach(() => toastQueue.clear());

describe('a failed action’s toast', () => {
  it('leaves an app another Claude Manager shows to the question about taking it over', async () => {
    const { user, unmount } = renderWithProviders(<Actions />);
    await user.click(await screen.findByRole('button', { name: 'elsewhere' }));
    expect(toastQueue.visibleToasts).toHaveLength(0);

    await user.click(screen.getByRole('button', { name: 'busy' }));
    expect(toastQueue.visibleToasts).toHaveLength(1);
    unmount();
  });
});
