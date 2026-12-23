// A picture looked at stays in view as the conversation goes on around the row it was opened from.
import { act, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { LinkAccountProvider } from '@/features/accounts/browser/webLinks';
import { createMockConnection } from '@/ipc/mock';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { groupRows, TranscriptFrame } from '../ChatTranscript';
import type { ToolItem } from '../chatModel';
import { imageBlob } from '../kit/imageBlobs';

const ACCOUNT = sampleInstance('work').instance;
const PNG = Uint8Array.from([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10]);
const DATA = 'iVBORw0KGgo=';
const VIEWER = { name: '圖片檢視' };

const read = (name: string, data: string | null): ToolItem => ({
  kind: 'tool',
  id: `read-${name}`,
  tool: 'Read',
  input: { file_path: `/Users/me/Developer/app/${name}` },
  state: 'done',
  output: '',
  detail: { kind: 'image', mediaType: 'image/png', data, bytes: data ? PNG.length : 900_000 },
});

/** A running conversation that has read `first`, its line open; `goOn` gives it more. */
async function show(first: ToolItem) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const readPicture = vi
    .spyOn(connection.host, 'readSharedImage')
    .mockResolvedValue(new Blob([PNG]));
  let goOn: (calls: readonly ToolItem[]) => void = () => {};
  function Conversation() {
    const [calls, setCalls] = useState<readonly ToolItem[]>([first]);
    goOn = setCalls;
    return (
      <LinkAccountProvider value={ACCOUNT.id}>
        <TranscriptFrame
          tabId="tab"
          rows={groupRows(calls)}
          isRunning
          isLive
          onShowTerminal={() => {}}
        />
      </LinkAccountProvider>
    );
  }
  const { user } = renderWithProviders(<Conversation />, { connection });
  await user.click(await screen.findByRole('button', { name: /讀取了/ }));
  return { user, readPicture, goOn: (...calls: ToolItem[]) => act(() => goOn([first, ...calls])) };
}

const inView = () => screen.getByRole('dialog', VIEWER).querySelector('img')?.src ?? '';

beforeEach(() => {
  let made = 0;
  URL.createObjectURL = vi.fn(() => {
    made += 1;
    return `blob:picture-${made}`;
  });
  URL.revokeObjectURL = vi.fn();
});
afterEach(() => vi.restoreAllMocks());

describe('a picture in view', () => {
  it.each([
    ['whose bytes came along', DATA, /放大圖片/],
    ['read from its folder', null, /^打開圖片/],
  ])('stays there as Claude reads one more: %s', async (_, data, button) => {
    const { user, goOn } = await show(read('first.png', data));
    await user.click(screen.getByRole('button', { name: button }));
    await screen.findByRole('dialog', VIEWER);
    const url = inView();

    goOn(read('second.png', DATA));
    expect(inView()).toBe(url);
    goOn(read('second.png', DATA), read('third.png', DATA));
    expect(inView()).toBe(url);
    // Still to be saved or copied, and let go of once closed.
    expect(imageBlob(url)?.size).toBe(PNG.length);
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(imageBlob(url)).toBeNull();
  });

  it('opens once it is read, whatever Claude read in between', async () => {
    const { user, readPicture, goOn } = await show(read('first.png', null));
    let bring: (file: Blob) => void = () => {};
    readPicture.mockReturnValueOnce(
      new Promise((resolve) => {
        bring = resolve;
      }),
    );
    await user.click(screen.getByRole('button', { name: /^打開圖片/ }));
    goOn(read('second.png', DATA));
    // The row it was pressed in is another by now, and still says that it is on its way.
    expect(screen.getByRole('button', { name: /^打開圖片/ })).toHaveAttribute('aria-busy', 'true');
    await act(async () => bring(new Blob([PNG])));
    expect(await screen.findByRole('dialog', VIEWER)).toBeInTheDocument();
  });
});
