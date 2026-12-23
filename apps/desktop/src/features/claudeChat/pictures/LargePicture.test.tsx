// A picture too large to come along opens from the file Claude read, through the rows as they are.
import { screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { LinkAccountProvider } from '@/features/accounts/browser/webLinks';
import type { InstanceId } from '@/gen/proto';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import type { ToolItem } from '../chatModel';
import { imageBlob } from '../kit/imageBlobs';
import { RowView } from '../transcript/RowView';
import { groupRows } from '../transcript/rows';

const ACCOUNT = sampleInstance('work').instance;
const PATH = '/Users/me/Developer/app/shot.png';
const PNG = Uint8Array.from([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10]);
const OPEN = /^打開圖片/;

const read = (path: string, bytes: number | null): ToolItem => ({
  kind: 'tool',
  id: `read-${path}`,
  tool: 'Read',
  input: { file_path: path },
  state: 'done',
  output: '',
  detail: { kind: 'image', mediaType: 'image/png', data: null, bytes },
});

/** The row of `calls`, unfolded; the file has `size` bytes by now. */
async function show(
  calls: ToolItem[],
  { account = ACCOUNT.id, size }: { account?: InstanceId | null; size?: number } = {},
) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const file = new Blob([PNG, new Uint8Array((size ?? PNG.length) - PNG.length)]);
  const readPicture = vi.spyOn(connection.host, 'readSharedImage').mockResolvedValue(file);
  const [row] = groupRows(calls);
  if (!row) throw new Error('no row');
  const { user, unmount } = renderWithProviders(
    <LinkAccountProvider value={account}>
      <RowView
        row={row}
        tabId="tab"
        isStreaming={false}
        openLink={() => {}}
        openPath={() => {}}
        copy={() => {}}
        onShowTerminal={() => {}}
      />
    </LinkAccountProvider>,
    { connection },
  );
  await user.click(await screen.findByRole('button', { name: /讀取了/ }));
  return { user, unmount, readPicture };
}

beforeEach(() => {
  let made = 0;
  URL.createObjectURL = vi.fn(() => {
    made += 1;
    return `blob:picture-${made}`;
  });
  URL.revokeObjectURL = vi.fn();
});
afterEach(() => {
  vi.restoreAllMocks();
  toastQueue.clear();
});

describe('a picture too large to come along', () => {
  it('opens from the file it was read from, and is let go of once closed', async () => {
    const { user, readPicture } = await show([read(PATH, 900_000)], { size: 900_000 });
    const open = screen.getByRole('button', { name: OPEN });
    expect(open).toHaveAccessibleName('打開圖片 900 kB');
    expect(readPicture).not.toHaveBeenCalled();
    await user.click(open);
    expect(readPicture.mock.calls).toEqual([[ACCOUNT.id, PATH]]);
    expect(await screen.findByRole('dialog', { name: '圖片檢視' })).toBeInTheDocument();
    // Saved or copied, it goes by what it is.
    expect(imageBlob('blob:picture-1')?.type).toBe('image/png');
    expect(screen.queryByText(/這個檔案又改過/)).toBeNull();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:picture-1');
    expect(imageBlob('blob:picture-1')).toBeNull();
  });

  it('says that the file is not as Claude read it', async () => {
    const { user } = await show([read(PATH, 900_000)], { size: 800_000 });
    await user.click(screen.getByRole('button', { name: OPEN }));
    expect(await screen.findByText(/這個檔案又改過/)).toBeInTheDocument();
  });

  it('opens the one of its own call among several', async () => {
    const other = '/Users/me/Developer/app/other.png';
    const { user, readPicture } = await show([read(PATH, 900_000), read(other, 700_000)]);
    await user.click(screen.getByRole('button', { name: /other\.png/ }));
    await user.click(screen.getByRole('button', { name: OPEN }));
    expect(readPicture.mock.calls).toEqual([[ACCOUNT.id, other]]);
  });

  it.each([
    [apiError('folder_not_shared', 'outside'), '圖片不在共用資料夾裡', /打不開。.*再讀一次/],
    [apiError('not_found', 'gone'), '找不到這個檔案', /shot\.png 不存在/],
    [
      apiError('invalid_request', 'large', { reason: 'tooLarge' }),
      '圖片超過 64 MB，不能在這裡打開。',
      null,
    ],
    [
      apiError('invalid_request', 'text', { reason: 'notPicture' }),
      '這個檔案已經不是能顯示的圖片，不能在這裡打開。',
      null,
    ],
  ])('says why it cannot be opened, and lets it be tried again', async (error, title, more) => {
    const { user, readPicture } = await show([read(PATH, 900_000)]);
    readPicture.mockRejectedValueOnce(error);
    await user.click(screen.getByRole('button', { name: OPEN }));
    expect(await screen.findByText(title)).toBeInTheDocument();
    if (more) expect(screen.getByText(more)).toBeInTheDocument();
    expect(screen.queryByRole('dialog')).toBeNull();
    await user.click(screen.getByRole('button', { name: OPEN }));
    expect(await screen.findByRole('dialog', { name: '圖片檢視' })).toBeInTheDocument();
  });

  it('is read once however often it is pressed meanwhile, and dropped when its row is gone', async () => {
    const { user, unmount, readPicture } = await show([read(PATH, 900_000)]);
    let bring: (file: Blob) => void = () => {};
    readPicture.mockReturnValueOnce(
      new Promise((resolve) => {
        bring = resolve;
      }),
    );
    const open = screen.getByRole('button', { name: OPEN });
    await user.dblClick(open);
    expect(open).toHaveAttribute('aria-busy', 'true');
    expect(readPicture).toHaveBeenCalledTimes(1);
    unmount();
    bring(new Blob([PNG]));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(URL.createObjectURL).not.toHaveBeenCalled();
  });

  it('only says it is too large where whose file it is, or which, is not known', async () => {
    await show([read(PATH, 900_000)], { account: null });
    expect(screen.getByText('圖片太大，沒有顯示縮圖')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: OPEN })).toBeNull();
  });
});
