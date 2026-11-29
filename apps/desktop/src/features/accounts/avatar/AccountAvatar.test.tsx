import { fireEvent, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { SidebarAccountItem } from '@/app/SidebarAccountItem';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import type { InstanceAvatar } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountAvatar } from './AccountAvatar';

/** Answers `instance.avatar` only when the test says so. */
function pausedPictures() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const answer = connection.client.call.bind(connection.client);
  let release: (result: InstanceAvatar | null) => void = () => {};
  let refuse: (error: Error) => void = () => {};
  const call = vi.spyOn(connection.client, 'call').mockImplementation((method, params) => {
    if (method !== 'instance.avatar') return answer(method, params);
    return new Promise((resolve, reject) => {
      release = resolve as typeof release;
      refuse = reject;
    });
  });
  const avatarCalls = () => call.mock.calls.filter(([method]) => method === 'instance.avatar');
  return {
    connection,
    avatarCalls,
    release: (result: InstanceAvatar | null) => release(result),
    refuse: (error: Error) => refuse(error),
  };
}

const face = (container: HTMLElement) => {
  const element = container.querySelector<HTMLElement>('[data-size]');
  if (!element) throw new Error('no avatar');
  return element;
};

describe('an account’s avatar', () => {
  it('shows the initial on its color until the picture is read and drawn', async () => {
    const { connection, release, avatarCalls } = pausedPictures();
    const { instance } = sampleInstance('personal');
    const { container, unmount } = renderWithProviders(<AccountAvatar instance={instance} />, {
      connection,
    });
    await waitFor(() => expect(avatarCalls()).toHaveLength(1));
    expect(avatarCalls()[0]?.[1]).toEqual({ instance: instance.id });
    expect(face(container)).toHaveTextContent('P');
    expect(container.querySelector('img')).toBeNull();

    const version = instance.avatar ?? '';
    release({ version, dataUrl: 'data:image/png;base64,AAAA' });
    const image = await waitFor(() => {
      const found = container.querySelector('img');
      if (!found) throw new Error('not yet');
      return found;
    });
    // Still the initial while the picture decodes.
    expect(face(container)).toHaveTextContent('P');
    fireEvent.load(image);
    expect(face(container)).toHaveAttribute('data-picture', 'true');
    expect(face(container)).not.toHaveTextContent('P');
    expect(face(container)).toHaveAttribute('aria-hidden', 'true');
    unmount();
  });

  it('goes back to the initial when the picture can’t be read or drawn', async () => {
    const first = pausedPictures();
    const { instance } = sampleInstance('research');
    const unreadable = renderWithProviders(<AccountAvatar instance={instance} />, {
      connection: first.connection,
    });
    await waitFor(() => expect(first.avatarCalls()).toHaveLength(1));
    first.refuse(new DaemonError(apiError('not_found', 'no picture')));
    await waitFor(() => expect(first.avatarCalls().length).toBeGreaterThanOrEqual(1));
    expect(face(unreadable.container)).toHaveTextContent('R');
    unreadable.unmount();

    const second = pausedPictures();
    const broken = renderWithProviders(<AccountAvatar instance={instance} />, {
      connection: second.connection,
    });
    await waitFor(() => expect(second.avatarCalls()).toHaveLength(1));
    second.release({ version: instance.avatar ?? '', dataUrl: 'data:image/png;base64,broken' });
    const image = await waitFor(() => {
      const found = broken.container.querySelector('img');
      if (!found) throw new Error('not yet');
      return found;
    });
    fireEvent.error(image);
    expect(broken.container.querySelector('img')).toBeNull();
    expect(face(broken.container)).toHaveTextContent('R');
    expect(face(broken.container)).not.toHaveAttribute('data-picture');
    broken.unmount();
  });

  it('asks for nothing when the account has no picture', async () => {
    const { connection, avatarCalls } = pausedPictures();
    const { container, unmount } = renderWithProviders(
      <AccountAvatar instance={sampleInstance('work').instance} />,
      { connection },
    );
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(avatarCalls()).toEqual([]);
    expect(face(container)).toHaveTextContent('W');
    unmount();
  });

  it('shows in the sidebar, beside the account’s name', async () => {
    const view = sampleInstance('personal');
    const { unmount } = renderWithProviders(<SidebarAccountItem view={view} isCurrent={false} />);
    const item = await screen.findByRole('link', { name: /Personal/ });
    const image = await waitFor(() => {
      const found = item.querySelector('img');
      if (!found) throw new Error('not read yet');
      return found;
    });
    expect(image.getAttribute('src')).toMatch(/^data:image\//);
    fireEvent.load(image);
    expect(image.parentElement).toHaveAttribute('data-picture', 'true');
    expect(item).toHaveTextContent('Personal');
    unmount();
  });
});
