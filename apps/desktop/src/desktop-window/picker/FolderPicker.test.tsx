import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { I18nProvider } from 'react-aria-components';
import { I18nextProvider } from 'react-i18next';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import type { PickerMessage } from '../protocol';
import { FolderPicker } from './FolderPicker';
import type { HostListing, PickerHost, Places } from './pickerWire';

const places: Places = {
  account: 'Work',
  start: null,
  computer: [
    { kind: 'home', name: 'ann', path: '/Users/ann' },
    { kind: 'desktop', name: 'Desktop', path: '/Users/ann/Desktop' },
  ],
  shared: [{ name: 'app', path: '/Users/ann/app', readOnly: false, available: true }],
  linuxHome: '/home/ann',
};

function listing(path: string, entries: [string, 'shared' | 'none'][]): HostListing {
  return {
    path,
    parent: path === '/' ? null : path.slice(0, path.lastIndexOf('/')) || '/',
    sharing: path.startsWith('/Users/ann/app') ? 'shared' : 'none',
    entries: entries.map(([name, sharing]) => ({
      name,
      path: `${path}/${name}`,
      sharing,
      hidden: name.startsWith('.'),
    })),
    truncated: false,
  };
}

const LISTINGS: Record<string, HostListing> = {
  '/Users/ann': listing('/Users/ann', [
    ['app', 'shared'],
    ['Desktop', 'none'],
    ['notes', 'none'],
  ]),
  '/Users/ann/notes': listing('/Users/ann/notes', []),
};

const message: PickerMessage = {
  type: 'picker',
  request: 3,
  title: 'Select a folder for Claude Code',
  acceptLabel: 'Select',
  multiple: false,
  language: 'zh-TW',
  platform: 'macos',
};

function renderPicker(overrides: Partial<PickerHost> = {}) {
  const host: PickerHost = {
    places: vi.fn(async () => places),
    list: vi.fn(async (_request: number, path: string) => {
      const found = LISTINGS[path];
      if (!found) throw { code: 'folder_access_denied', message: 'the folder cannot be read' };
      return found;
    }),
    linuxList: vi.fn(async () => ({
      path: '/home/ann',
      parent: '/home',
      entries: ['projects'],
      truncated: false,
    })),
    makeFolder: vi.fn(
      async (_request: number, parent: string, name: string) => `${parent}/${name}`,
    ),
    browse: vi.fn(async () => null),
    answer: vi.fn(async () => {}),
    ...overrides,
  };
  const onDone = vi.fn();
  render(
    <I18nextProvider i18n={i18n}>
      <I18nProvider locale="zh-TW">
        <FolderPicker message={message} host={host} isOpen onDone={onDone} onGone={() => {}} />
      </I18nProvider>
    </I18nextProvider>,
  );
  return { host, onDone, user: userEvent.setup() };
}

const accept = (name: RegExp | string) => screen.getByRole('button', { name });
/** What the eye reads: what the picker announces is in the page a moment later too. */
const SHOWN = { ignore: 'script, style, .visually-hidden' };

beforeEach(async () => {
  await i18n.changeLanguage('zh-TW');
});

describe('the folder picker', () => {
  it('opens at home, names it, and shares it as it is chosen', async () => {
    const { host, onDone, user } = renderPicker();
    const dialog = await screen.findByRole('dialog', { name: '選擇資料夾' });
    expect(within(dialog).getByText('Select a folder for Claude Code')).toBeInTheDocument();
    expect(await screen.findByRole('row', { name: '桌面' })).toBeInTheDocument();
    expect(
      screen.getByText('這個資料夾會共用給「Work」，Claude 可以讀寫裡面的檔案。', SHOWN),
    ).toBeInTheDocument();
    await user.click(accept('共用並選擇'));
    expect(host.answer).toHaveBeenCalledWith(3, {
      kind: 'host',
      paths: ['/Users/ann'],
      share: true,
    });
    await waitFor(() => expect(onDone).toHaveBeenCalledTimes(1));
  });

  it('chooses the selected folder, which needs no sharing when the account has it', async () => {
    const { host, user } = renderPicker();
    await user.click(await screen.findByRole('row', { name: 'app' }));
    expect(screen.getByText('「Work」已經可以使用這個資料夾。')).toBeInTheDocument();
    await user.click(accept('選擇'));
    expect(host.answer).toHaveBeenCalledWith(3, {
      kind: 'host',
      paths: ['/Users/ann/app'],
      share: true,
    });
  });

  it('opens a folder with a double click and goes back up with Backspace', async () => {
    const { user } = renderPicker();
    await user.dblClick(await screen.findByRole('row', { name: 'notes' }));
    expect(await screen.findByText('這裡沒有其他資料夾')).toBeInTheDocument();
    await user.keyboard('{Backspace}');
    expect(await screen.findByRole('row', { name: 'notes', selected: true })).toBeInTheDocument();
  });

  it('offers to replace the shared folders inside the chosen one, and asks again', async () => {
    const answer = vi
      .fn<PickerHost['answer']>()
      .mockRejectedValueOnce({
        code: 'folder_contains_shared',
        message: 'contains',
        params: { path: '/Users/ann', folders: '/Users/ann/app', count: '1' },
      })
      .mockResolvedValue();
    const { onDone, user } = renderPicker({ answer });
    await screen.findByRole('row', { name: 'notes' });
    await user.click(accept('共用並選擇'));
    expect(await screen.findByText(/裡已有共用資料夾/)).toHaveTextContent('「個人資料夾」');
    await user.click(screen.getByRole('button', { name: '取代並共用' }));
    expect(answer).toHaveBeenLastCalledWith(3, {
      kind: 'host',
      paths: ['/Users/ann'],
      share: true,
      replace: true,
    });
    await waitFor(() => expect(onDone).toHaveBeenCalled());
  });

  it('chooses a Linux folder by its Linux path', async () => {
    const { host, user } = renderPicker();
    await screen.findByRole('row', { name: 'notes' });
    const options = within(screen.getByRole('listbox', { name: '位置' })).getAllByRole('option');
    await user.click(options.at(-1) as HTMLElement);
    expect(await screen.findByRole('row', { name: 'projects' })).toBeInTheDocument();
    expect(screen.getByText('/home/ann')).toBeInTheDocument();
    await user.click(accept('選擇'));
    expect(host.answer).toHaveBeenCalledWith(3, { kind: 'linux', paths: ['/home/ann'] });
  });

  it('says why a folder cannot be opened, by its name, with a way to try again', async () => {
    const { host, user } = renderPicker();
    await user.click(await screen.findByRole('option', { name: '桌面' }));
    expect(await screen.findByText('Claude Manager 無法開啟「桌面」', SHOWN)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '再試一次' }));
    expect(host.list).toHaveBeenLastCalledWith(3, '/Users/ann/Desktop');
    expect(accept('選擇')).toBeDisabled();
  });

  it('cancels with Escape', async () => {
    const { host, onDone, user } = renderPicker();
    await screen.findByRole('row', { name: 'notes' });
    await user.keyboard('{Escape}');
    expect(host.answer).toHaveBeenCalledWith(3, { kind: 'cancel' });
    expect(onDone).toHaveBeenCalledTimes(1);
  });

  it('cancels on a click of the backdrop only, not of the page itself', async () => {
    const { host, onDone, user } = renderPicker();
    await screen.findByRole('row', { name: 'notes' });
    // WebKit aims a double click whose rows changed in between at <html>.
    await user.click(document.documentElement);
    expect(host.answer).not.toHaveBeenCalled();
    const backdrop = document.querySelector('.overlay');
    expect(backdrop).toBeInstanceOf(HTMLElement);
    await user.click(backdrop as HTMLElement);
    expect(host.answer).toHaveBeenCalledWith(3, { kind: 'cancel' });
    expect(onDone).toHaveBeenCalledTimes(1);
  });

  it('closes at once when the shell says the picker is no longer open', async () => {
    const { onDone } = renderPicker({
      places: async () => {
        throw { code: 'not_found', message: 'no picker' };
      },
    });
    await waitFor(() => expect(onDone).toHaveBeenCalledTimes(1));
  });
});
