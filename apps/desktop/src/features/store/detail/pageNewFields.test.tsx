import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { StorePluginPage } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useProgressStore } from '../data/installProgress';
import { PluginPage } from './PluginPage';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;
type Answer = (method: MethodName, params: unknown, original: Call) => Promise<unknown> | null;

const RADAR_NOTES =
  '新增提醒門檻：每個帳號可以自己決定剩多少時提醒。\n深色模式下的額度條與格線更清楚。\n修正帳號名稱太長時被截斷。';

afterEach(() => {
  window.history.replaceState(null, '', '/');
  useProgressStore.setState({ bySlug: {} });
  vi.restoreAllMocks();
});

function connect(): MockConnection {
  window.history.replaceState(null, '', '/');
  return createMockConnection({ live: false, latency: 0 });
}

/** Lets `answer` take the calls it returns a promise for; the mock answers the rest. */
function answerCalls(connection: MockConnection, answer: Answer) {
  const original = connection.client.call.bind(connection.client) as Call;
  return vi
    .spyOn(connection.client, 'call')
    .mockImplementation(
      ((method: MethodName, params: unknown) =>
        answer(method, params, original) ??
        original(method, params)) as typeof connection.client.call,
    );
}

/** A connection whose page for any plugin is changed by `edit` first. */
function withPage(edit: (page: StorePluginPage) => StorePluginPage): MockConnection {
  const connection = connect();
  answerCalls(connection, (method, params, original) =>
    method === 'store.plugin'
      ? (original(method, params) as Promise<StorePluginPage>).then(edit)
      : null,
  );
  return connection;
}

function renderPage(slug: string, connection = connect()) {
  return renderWithProviders(<PluginPage />, {
    connection,
    route: '/store/$slug',
    path: `/store/${slug}`,
  });
}

async function findHead(name: string): Promise<HTMLElement> {
  await screen.findByRole('heading', { level: 1, name });
  return screen.getByRole('region', { name });
}

function partOf(title: string): HTMLElement {
  return screen.getByRole('region', { name: title });
}

/** The developer's picture, or their initial in its place. */
function markOf(developer: HTMLElement, name: string): Element {
  const mark =
    within(developer).getByText(name).parentElement?.parentElement?.previousElementSibling;
  if (!mark) throw new Error(`no mark for ${name}`);
  return mark;
}

/** What a version under 版本紀錄 says, each paragraph as written. */
function paragraphsOf(item: HTMLElement): string[] {
  return [...item.querySelectorAll('p')].map((paragraph) => paragraph.textContent ?? '');
}

describe('maintenance on a plugin’s page', () => {
  it('says what the developer wrote about it, even where it is installed', async () => {
    renderPage('translate-polish');
    const head = await findHead('翻譯潤稿');
    expect(within(head).getByText('維護中')).toBeInTheDocument();
    expect(
      within(head).getByText('正在修正與新版 Claude CLI 的相容問題，暫停安裝；已安裝的照常運作。'),
    ).toBeInTheDocument();
    expect(
      within(head).getByText('在對話中選取文字，一鍵翻譯或潤飾成更自然的說法。'),
    ).toBeInTheDocument();
    const buttons = within(head).getAllByRole('button');
    expect(buttons.map((button) => button.textContent)).toEqual(['開啟']);
    expect(buttons[0]).toBeEnabled();
  });

  it('rests 安裝 with the developer’s words as the reason', async () => {
    const note = '伺服器搬家中，<em>週五</em>前恢復。';
    renderPage(
      'quick-actions',
      withPage((page) => ({ ...page, maintenance: true, maintenanceNote: note })),
    );
    const head = await findHead('快捷指令');
    const button = within(head).getByRole('button', { name: '安裝' });
    expect(button).toBeDisabled();
    expect(button).toHaveAccessibleDescription(expect.stringContaining(note));
    expect(within(head).getByText(note)).toBeInTheDocument();
    expect(head.querySelector('em')).toBeNull();
    expect(within(head).queryByText('開發者正在更新它，暫時無法安裝。')).toBeNull();
  });

  it('says nothing more for an installed plugin when the developer wrote nothing', async () => {
    renderPage(
      'translate-polish',
      withPage((page) => ({ ...page, maintenanceNote: null })),
    );
    const head = await findHead('翻譯潤稿');
    expect(within(head).queryByText('維護中')).toBeNull();
  });
});

describe('screenshot captions', () => {
  it('puts what each screenshot shows under it, and with it when enlarged', async () => {
    const { user } = renderPage('quota-radar');
    await findHead('額度雷達');
    const strip = partOf('「額度雷達」的截圖');
    const shots = within(strip).getAllByRole('button', { name: /^放大第 \d 張截圖，共 5 張$/ });
    expect(shots[0]).toHaveAccessibleDescription('每個帳號的額度條排在一起，誰快用完一眼就知道。');
    expect(shots[1]).toHaveAccessibleDescription('一週的用量走勢，看得出哪幾天用得最兇。');
    expect(shots[2]).not.toHaveAttribute('aria-describedby');
    expect(within(strip).getByText('請 Claude 讀你的用量，說說可以怎麼省。')).toBeInTheDocument();

    await waitFor(() => expect(strip.querySelectorAll('img')).toHaveLength(5));
    const [first] = shots;
    if (!first) throw new Error('no screenshot');
    await user.click(first);
    const viewer = await screen.findByRole('dialog', { name: '圖片檢視' });
    expect(
      within(viewer).getByText('每個帳號的額度條排在一起，誰快用完一眼就知道。'),
    ).toBeInTheDocument();
    await user.click(within(viewer).getByRole('button', { name: '下一張' }));
    expect(within(viewer).getByText('一週的用量走勢，看得出哪幾天用得最兇。')).toBeInTheDocument();
    await user.click(within(viewer).getByRole('button', { name: '下一張' }));
    expect(within(viewer).queryByText('一週的用量走勢，看得出哪幾天用得最兇。')).toBeNull();
    expect(viewer.querySelectorAll('p')).toHaveLength(0);
  });

  it('shows a caption as the developer typed it, never as markup', async () => {
    const caption = '<img src=x onerror=alert(1)>設定畫面';
    renderPage(
      'quota-radar',
      withPage((page) => ({ ...page, captions: page.screenshots.map(() => caption) })),
    );
    await findHead('額度雷達');
    const strip = partOf('「額度雷達」的截圖');
    expect(within(strip).getAllByText(caption)).toHaveLength(5);
    await waitFor(() => expect(strip.querySelectorAll('img')).toHaveLength(5));
  });

  it('adds no caption lines to screenshots without any', async () => {
    renderPage('team-bridge');
    await findHead('團隊通知橋');
    const strip = partOf('「團隊通知橋」的截圖');
    expect(strip.querySelectorAll('p')).toHaveLength(0);
    for (const shot of within(strip).getAllByRole('button', { name: /^放大第/ })) {
      expect(shot).not.toHaveAttribute('aria-describedby');
    }
  });
});

describe('the developer’s details', () => {
  it('shows their picture and their https links, which open in the browser', async () => {
    const connection = connect();
    const call = vi.spyOn(connection.client, 'call');
    const external = vi.spyOn(connection.host, 'openExternal').mockResolvedValue();
    const { user } = renderPage('quota-radar', connection);
    await findHead('額度雷達');
    const developer = partOf('開發者');
    const mark = markOf(developer, 'Claude Manager 團隊');
    await waitFor(() => expect(mark.querySelector('img')).not.toBeNull());
    expect(mark.querySelector('img')).toHaveAttribute('alt', '');
    expect(mark.textContent).toBe('');
    expect(call).toHaveBeenCalledWith('store.image', { path: 'avatars/cm-team.svg' });

    const links = within(developer).getByRole('list', { name: '開發者的連結' });
    expect(
      within(links)
        .getAllByRole('link')
        .map((link) => link.getAttribute('aria-label')),
    ).toEqual([
      '網站：claude-manager.example.com',
      '支援：claude-manager.example.com',
      '隱私權：隱私權政策',
    ]);
    await user.click(within(links).getByRole('link', { name: '隱私權：隱私權政策' }));
    expect(external).toHaveBeenCalledWith('https://claude-manager.example.com/privacy');
    await user.click(within(links).getByRole('link', { name: '網站：claude-manager.example.com' }));
    expect(external).toHaveBeenLastCalledWith('https://claude-manager.example.com');
  });

  it('leaves out every link that isn’t https', async () => {
    const connection = withPage((page) => ({
      ...page,
      publisher: {
        ...page.publisher,
        website: 'http://plain.example.com',
        support: 'javascript:alert(1)',
        privacy: 'https://quiet.example.com/privacy',
      },
    }));
    const external = vi.spyOn(connection.host, 'openExternal').mockResolvedValue();
    const { user } = renderPage('quota-radar', connection);
    await findHead('額度雷達');
    const links = within(partOf('開發者')).getByRole('list', { name: '開發者的連結' });
    const shown = within(links).getAllByRole('link');
    expect(shown.map((link) => link.getAttribute('aria-label'))).toEqual(['隱私權：隱私權政策']);
    await user.click(shown[0] as HTMLElement);
    expect(external).toHaveBeenCalledTimes(1);
    expect(external).toHaveBeenCalledWith('https://quiet.example.com/privacy');
  });

  it('shows their initial and no links when they gave neither', async () => {
    const connection = connect();
    const call = vi.spyOn(connection.client, 'call');
    renderPage('team-bridge', connection);
    await findHead('團隊通知橋');
    const developer = partOf('開發者');
    expect(markOf(developer, '鏈橋科技').textContent).toBe('鏈');
    expect(markOf(developer, '鏈橋科技').querySelector('img')).toBeNull();
    expect(within(developer).queryByRole('list', { name: '開發者的連結' })).toBeNull();
    expect(
      call.mock.calls.some(
        ([method, params]) =>
          method === 'store.image' &&
          String((params as { path: string }).path).startsWith('avatars/'),
      ),
    ).toBe(false);
  });
});

describe('version notes', () => {
  it('puts what changed under each version that says, line breaks kept', async () => {
    renderPage('quota-radar');
    await findHead('額度雷達');
    const versions = partOf('版本紀錄');
    const [newest, second, third] = within(within(versions).getByRole('list')).getAllByRole(
      'listitem',
    );
    if (!newest || !second || !third) throw new Error('missing versions');
    expect(paragraphsOf(newest)).toEqual([
      RADAR_NOTES,
      expect.stringContaining('需要 0.1.56 以上'),
    ]);
    expect(paragraphsOf(second)).toEqual([
      '支援 Claude Manager 0.1.56 的帳號狀態，停止中的帳號不再顯示 0%。',
      expect.stringContaining('需要 0.1.56 以上'),
    ]);
    expect(paragraphsOf(third)).toEqual([expect.stringContaining('需要 0.1.56 以上')]);
  });

  it('shows notes as the developer typed them, never as markup', async () => {
    const notes = '<script>alert(1)</script>\n**不是粗體** [不是連結](https://example.com)';
    renderPage(
      'quota-radar',
      withPage((page) => ({
        ...page,
        versions: page.versions.map((version, index) =>
          index === 0 ? { ...version, notes } : version,
        ),
      })),
    );
    await findHead('額度雷達');
    const versions = partOf('版本紀錄');
    const [newest] = within(within(versions).getByRole('list')).getAllByRole('listitem');
    if (!newest) throw new Error('no version');
    expect(paragraphsOf(newest)[0]).toBe(notes);
    expect(newest.querySelector('script, strong, a')).toBeNull();
    expect(within(newest).queryByRole('link')).toBeNull();
  });

  it('opens a long note with 更多', async () => {
    vi.spyOn(Element.prototype, 'scrollHeight', 'get').mockImplementation(function (this: Element) {
      return this.hasAttribute('data-clamped') ? 120 : 0;
    });
    const { user } = renderPage('quota-radar');
    await findHead('額度雷達');
    const versions = partOf('版本紀錄');
    const [newest] = within(within(versions).getByRole('list')).getAllByRole('listitem');
    if (!newest) throw new Error('no version');
    const more = await within(newest).findByRole('button', { name: '更多' });
    await user.click(more);
    expect(within(newest).queryByRole('button', { name: '更多' })).toBeNull();
    expect(within(newest).getByText(/新增提醒門檻/)).not.toHaveAttribute('data-clamped');
  });

  it('shows only the size and requirement for versions without notes', async () => {
    renderPage(
      'quota-radar',
      withPage((page) => ({
        ...page,
        versions: page.versions.map((version) => ({ ...version, notes: null })),
      })),
    );
    await findHead('額度雷達');
    const versions = partOf('版本紀錄');
    for (const item of within(within(versions).getByRole('list')).getAllByRole('listitem')) {
      expect(paragraphsOf(item)).toEqual([expect.stringContaining('需要 0.1.56 以上')]);
    }
  });
});
