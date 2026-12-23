import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { StoreListing, StorePluginPage } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import featuredCss from './catalog/FeaturedShelf.module.css?raw';
import { PluginCard } from './catalog/PluginCard';
import cardCss from './catalog/PluginCard.module.css?raw';
import { AboutBlock } from './detail/AboutBlock';
import aboutCss from './detail/AboutBlock.module.css?raw';
import headerCss from './detail/DetailHeader.module.css?raw';
import developerCss from './detail/DeveloperPane.module.css?raw';
import heroCss from './detail/PluginHero.module.css?raw';
import { ScreenshotStrip } from './detail/ScreenshotStrip';
import sheetCss from './install/InstallSheet.module.css?raw';
import abilityCss from './parts/AbilityList.module.css?raw';
import pauseCss from './parts/PauseNote.module.css?raw';
import { PluginIcon } from './parts/PluginIcon';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

const SCRIPTED_SVG =
  'data:image/svg+xml;utf8,<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script><rect width="9" height="9"/></svg>';
const ZALGO = `Z${'̶̷̸'.repeat(40)}a${'͛ͥ'.repeat(40)}lgo`;

/** A quiet mock whose pictures answer with the given address. */
function connectionWithPictures(address: string): MockConnection {
  const connection = createMockConnection({ live: false, latency: 0 });
  const original = connection.client.call.bind(connection.client) as Call;
  vi.spyOn(connection.client, 'call').mockImplementation(((method, params) =>
    method === 'store.image' || method === 'plugin.icon'
      ? Promise.resolve({ dataUrl: address })
      : original(method, params)) as typeof connection.client.call);
  return connection;
}

async function samplePage(slug: string): Promise<StorePluginPage> {
  const connection = createMockConnection({ live: false, latency: 0 });
  const page = await connection.client.call('store.plugin', { slug, language: 'zh-TW' });
  connection.dispose();
  return page;
}

function listingOf(page: StorePluginPage, patch: Partial<StoreListing> = {}): StoreListing {
  const { id, slug, name, summary, icon, kind, native, categories, version, build } = page;
  return {
    id,
    slug,
    name,
    summary,
    icon,
    kind,
    native,
    categories,
    publisher: { id: page.publisher.id, name: page.publisher.name, tier: page.publisher.tier },
    version,
    build,
    minApp: page.minApp,
    support: page.support,
    size: page.size,
    publishedAt: page.publishedAt,
    installs: page.installs,
    rating: { count: page.rating.count, average: page.rating.average },
    maintenance: page.maintenance,
    maintenanceNote: null,
    installed: false,
    ...patch,
  };
}

/** Every rule of a stylesheet whose selector ends at `name`, with its declarations. */
function declarationsOf(css: string, name: string): string[] {
  const text = css.replace(/\/\*[\s\S]*?\*\//g, '');
  const ending = new RegExp(`\\.${name}(?![\\w-])[^,{]*$`);
  return [...text.matchAll(/([^{}]*)\{([^{}]*)\}/g)]
    .filter(([, selector = '']) => selector.split(',').some((part) => ending.test(part.trim())))
    .flatMap(([, , body = '']) => body.split(';').map((declaration) => declaration.trim()));
}

describe('pictures from the store', () => {
  it('shows an icon only as an <img>, never as markup in the page', async () => {
    const connection = connectionWithPictures(SCRIPTED_SVG);
    const { container } = renderWithProviders(
      <PluginIcon path="icons/a.svg" name="甲" slug="a" size={56} />,
      { connection },
    );
    const image = await waitFor(() => {
      const found = container.querySelector('img');
      if (!found) throw new Error('no picture yet');
      return found;
    });
    expect(image.getAttribute('src')).toBe(SCRIPTED_SVG);
    expect(container.querySelector('svg, script, iframe, object, embed')).toBeNull();
  });

  it.each([
    ['a web address', 'https://example.com/icon.png'],
    ['a page as data', 'data:text/html,<script>alert(1)</script>'],
    ['a script address', 'javascript:alert(1)'],
  ])('falls back to the initial when handed %s', async (_, address) => {
    const connection = connectionWithPictures(address);
    const { container } = renderWithProviders(
      <PluginIcon path="icons/a.svg" name="甲乙" slug="a" size={56} />,
      { connection },
    );
    expect(await screen.findByText('甲')).toBeInTheDocument();
    expect(container.querySelector('img')).toBeNull();
  });

  it('shows an installed plugin’s own icon as an <img> as well', async () => {
    const connection = connectionWithPictures(SCRIPTED_SVG);
    const { container } = renderWithProviders(
      <PluginIcon path={null} installed="plg_a" name="甲" slug="a" size={96} />,
      { connection },
    );
    await waitFor(() => expect(container.querySelector('img')).not.toBeNull());
    expect(container.querySelector('img')?.getAttribute('src')).toBe(SCRIPTED_SVG);
    expect(container.querySelector('script')).toBeNull();
  });

  it('shows screenshots as <img> only', async () => {
    const connection = connectionWithPictures(SCRIPTED_SVG);
    const { container } = renderWithProviders(
      <ScreenshotStrip paths={['shots/a/1.svg', 'shots/a/2.svg']} name="甲" />,
      { connection },
    );
    await waitFor(() => expect(container.querySelectorAll('img')).toHaveLength(2));
    for (const image of container.querySelectorAll('img')) {
      expect(image.getAttribute('src')).toBe(SCRIPTED_SVG);
    }
    expect(container.querySelector('script, iframe, object, embed')).toBeNull();
  });
});

describe('a developer’s description', () => {
  const DESCRIPTION = [
    '<script>window.hacked = true</script>',
    '<img src="x" onerror="window.hacked = true">',
    '<a href="https://evil.example">html link</a>',
    '[secure](https://example.com/docs) [plain](http://example.com/plain) [script](javascript:alert(1))',
    'Bare https://example.com/bare and http://example.com/insecure addresses.',
    '![picture](https://example.com/picture.png)',
  ].join('\n\n');

  async function renderDescription() {
    const page = { ...(await samplePage('chat-export')), description: DESCRIPTION };
    const connection = createMockConnection({ live: false, latency: 0 });
    const openExternal = vi.spyOn(connection.host, 'openExternal').mockResolvedValue();
    const rendered = renderWithProviders(<AboutBlock page={page} />, { connection });
    await screen.findByRole('heading', { name: '介紹' });
    return { ...rendered, openExternal };
  }

  it('shows its HTML as words and loads nothing', async () => {
    const { container } = await renderDescription();
    expect(screen.getByText(/<script>window\.hacked = true<\/script>/)).toBeInTheDocument();
    expect(screen.getByText(/<img src="x" onerror=/)).toBeInTheDocument();
    expect(container.querySelector('script, img, iframe, object, embed, style')).toBeNull();
    expect((window as { hacked?: boolean }).hacked).toBeUndefined();
  });

  it('makes links of https addresses only', async () => {
    const { container } = await renderDescription();
    const hrefs = [...container.querySelectorAll('a')].map((link) => link.getAttribute('href'));
    expect(hrefs).toContain('https://example.com/docs');
    expect(hrefs).toContain('https://example.com/bare');
    for (const href of hrefs) expect(href).toMatch(/^https:\/\//);
    const marked = screen.getByRole('link', { name: 'secure' }).closest('p');
    expect(marked).toHaveTextContent('secure plain script');
    expect(marked?.querySelectorAll('a')).toHaveLength(1);
    const bare = screen.getByRole('link', { name: 'https://example.com/bare' }).closest('p');
    expect(bare).toHaveTextContent('http://example.com/insecure');
    expect(bare?.querySelectorAll('a')).toHaveLength(1);
  });

  it('opens a link in the browser, never in the app’s window', async () => {
    const { user, openExternal, router } = await renderDescription();
    const before = router.state.location.href;
    await user.click(screen.getByRole('link', { name: 'secure' }));
    expect(openExternal).toHaveBeenCalledWith('https://example.com/docs');
    expect(router.state.location.href).toBe(before);
  });
});

describe('words other people wrote', () => {
  it('shows names and summaries as plain text', async () => {
    const page = await samplePage('quota-radar');
    const item = listingOf(page, {
      name: '<b>粗體</b><img src=x onerror=alert(1)>',
      summary: '<i>斜體</i>',
      publisher: { id: 'x', name: '<u>開發者</u>', tier: 'regular' },
    });
    const { container } = renderWithProviders(
      <PluginCard item={item} state="get" onGet={vi.fn()} onUpdate={vi.fn()} onStop={vi.fn()} />,
    );
    expect(await screen.findByText('<b>粗體</b><img src=x onerror=alert(1)>')).toBeInTheDocument();
    expect(screen.getByText('<i>斜體</i>')).toBeInTheDocument();
    expect(screen.getByText('<u>開發者</u>')).toBeInTheDocument();
    expect(container.querySelector('b, i, u, img')).toBeNull();
  });

  it('keeps marks stacked on a name inside the box that holds it', async () => {
    const page = await samplePage('quota-radar');
    const item = listingOf(page, {
      name: ZALGO,
      summary: ZALGO,
      publisher: { id: 'x', name: ZALGO, tier: 'regular' },
    });
    renderWithProviders(
      <PluginCard item={item} state="get" onGet={vi.fn()} onUpdate={vi.fn()} onStop={vi.fn()} />,
    );
    const [name, developer, summary] = await screen.findAllByText(ZALGO);
    expect(name?.closest('.name')).not.toBeNull();
    expect(developer).toHaveClass('developer');
    expect(summary).toHaveClass('summary');
  });

  it.each([
    ['the card', cardCss, ['name', 'developer', 'summary']],
    ['the featured shelf', featuredCss, ['title', 'pitch', 'developer']],
    ['the page’s head', heroCss, ['name', 'summary', 'developerName', 'developerText']],
    ['the page’s header', headerCss, ['name']],
    ['the developer', developerCss, ['nameText', 'rowLink']],
    ['the description', aboutCss, ['description']],
    ['the abilities', abilityCss, ['why', 'text']],
    ['the install panel', sheetCss, ['titleText', 'publisher', 'doneTitle']],
    ['a pause note', pauseCss, ['text']],
  ])('clips what %s shows of it', (_, css, classes) => {
    for (const name of classes) {
      const declarations = declarationsOf(css, name);
      expect(declarations, `.${name}`).toContainEqual(
        expect.stringMatching(/^overflow: (hidden|clip)$/),
      );
    }
  });
});

describe('a plugin Claude Manager stopped', () => {
  const REASON = '這個版本會把分頁裡的表單內容傳到開發者的伺服器，已停止執行。';

  afterEach(() => {
    window.history.replaceState(null, '', '/');
  });

  function connectionAt(flags: string): MockConnection {
    window.history.replaceState(null, '', `/?store=${flags}`);
    return createMockConnection({ live: false, latency: 0 });
  }

  it('says so on its card, with the reason', async () => {
    const page = await samplePage('tab-tidy');
    renderWithProviders(
      <PluginCard
        item={listingOf(page)}
        state="blocked"
        block={{ action: 'disable', reason: REASON }}
        onGet={vi.fn()}
        onUpdate={vi.fn()}
        onStop={vi.fn()}
      />,
    );
    expect(await screen.findByText('官方停用')).toBeInTheDocument();
    expect(screen.getByText(REASON)).toBeInTheDocument();
    expect(screen.getByText('已停用')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /取得/ })).toBeNull();
  });

  it('shows its page signed out, from what this computer knows', async () => {
    const { PluginPage } = await import('./detail/PluginPage');
    const connection = connectionAt('closed,stopped');
    renderWithProviders(<PluginPage />, {
      connection,
      route: '/store/$slug',
      path: '/store/tab-tidy',
    });
    const title = await screen.findByRole('heading', { level: 1, name: '分頁整理' });
    expect(title).toBeInTheDocument();
    const head = title.closest('section') as HTMLElement;
    expect(within(head).getByText('官方停用')).toBeInTheDocument();
    expect(within(head).getByText(REASON)).toBeInTheDocument();
    expect(within(head).getByText('已停用')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: '這個插件會做的事' })).toBeInTheDocument();
    expect(screen.getByText('應用商店還沒有對你開放')).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: '評分' })).toBeNull();
  });

  it('says so on its page while signed in too', async () => {
    const { PluginPage } = await import('./detail/PluginPage');
    const connection = connectionAt('stopped');
    renderWithProviders(<PluginPage />, {
      connection,
      route: '/store/$slug',
      path: '/store/tab-tidy',
    });
    await screen.findByRole('heading', { name: '評分' }, { timeout: 3000 });
    const head = screen.getByRole('heading', { level: 1, name: '分頁整理' }).closest('section');
    expect(within(head as HTMLElement).getByText(REASON)).toBeInTheDocument();
    expect(within(head as HTMLElement).getByText('已停用')).toBeInTheDocument();
  });
});
