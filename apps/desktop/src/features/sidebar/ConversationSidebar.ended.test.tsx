// A conversation that ended while its tab is still open: told from one that was never opened and
// from one that runs, to the eye, to the pointer and to a screen reader.
import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { workConversation } from '@/ipc/mock/conversationIndex';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import tokens from '@/ui/tokens.css?raw';
import css from './SidebarRow.module.css?raw';
import { useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));

const APP = '/Users/me/Developer/app';
const SPEED = workConversation(5);
/** A sub-session, two levels down. */
const CALLERS = workConversation(2);

const store = () => useTerminalStore.getState();

function ended(kind: 'claude' | 'shell', resume?: string): string {
  const id = store().openTab(1, kind, APP, resume ? { chat: true, resume } : undefined);
  store().updateTab(id, { phase: 'exited', exitCode: 0 });
  return id;
}

async function rows() {
  const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
  const view = renderWithProviders(<TerminalArea view={sampleInstance('work')} />, { connection });
  const tree = await screen.findByRole('treegrid', { name: '對話列表' });
  await within(tree).findByRole('row', { name: /^首頁載入速度/ });
  return { ...view, row: (name: RegExp) => within(tree).getByRole('row', { name }) };
}

const ring = (row: HTMLElement) => row.querySelector<HTMLElement>('.ended');

afterEach(() => {
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useChatStore.setState({ chats: {} });
  store().closeAll();
});

describe('a conversation that ended, its tab still open', () => {
  it('has a mark and words of its own, unlike one never opened and one that runs', async () => {
    ended('claude', SPEED);
    const running = store().openTab(1, 'claude', APP, { chat: true, resume: workConversation(4) });
    store().updateTab(running, { phase: 'ready' });
    const { row, unmount } = await rows();
    const over = row(/^首頁載入速度/);
    expect(over).toHaveAccessibleName('首頁載入速度，已結束，分頁還開著');
    expect(ring(over)?.parentElement).toHaveAttribute('title', '已結束，分頁還開著');
    expect(over.querySelector('.live')).toBeNull();

    const never = row(/^整理 README 的安裝步驟/);
    expect(never).toHaveAccessibleName('整理 README 的安裝步驟，未執行');
    expect(ring(never)).toBeNull();

    const live = row(/^登入頁改用新的表單元件/);
    expect(live).toHaveAccessibleName(/，執行中$/);
    expect(live.querySelector('.live')).not.toBeNull();
    expect(ring(live)).toBeNull();
    unmount();
  });

  it('has it after the title where a sub-session or a shell shows something else before it', async () => {
    ended('claude', CALLERS);
    ended('shell');
    const { row, unmount } = await rows();
    for (const name of [/^檢查其他呼叫 refresh 的地方/, /^Shell/]) {
      const over = row(name);
      expect(over).toHaveAccessibleName(/，已結束，分頁還開著$/);
      const title = over.querySelector('[data-row-title]') as HTMLElement;
      const mark = ring(over) as HTMLElement;
      expect(title.compareDocumentPosition(mark)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    }
    unmount();
  });

  it('says first that something new came in it', async () => {
    useSidebarStore.setState({
      seen: { [sampleInstance('work').instance.id]: { since: 0, at: {} } },
    });
    ended('claude', SPEED);
    ended('shell');
    const { row, unmount } = await rows();
    const over = row(/^首頁載入速度/);
    expect(over).toHaveAccessibleName('首頁載入速度，已結束，分頁還開著，有新內容');
    expect(ring(over)).toBeNull();
    unmount();
  });
});

describe('the ring itself', () => {
  type Rgb = number[];
  const hex = (value: string): Rgb =>
    [1, 3, 5].map((at) => Number.parseInt(value.slice(at, at + 2), 16));
  /** Both colors of a `light-dark()` of the palette. */
  const token = (name: string): [Rgb, Rgb] => {
    const pair = new RegExp(`--${name}: light-dark\\((#\\w{6}), (#\\w{6})\\)`).exec(tokens);
    return [hex(pair?.[1] ?? ''), hex(pair?.[2] ?? '')];
  };
  const over = (color: Rgb, share: number, ground: Rgb): Rgb =>
    color.map((value, at) => value * share + (ground[at] ?? 0) * (1 - share));
  const luminance = (color: Rgb): number => {
    const [r = 0, g = 0, b = 0] = color.map((value) => {
      const part = value / 255;
      return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const contrast = (one: Rgb, other: Rgb): number => {
    const [dark = 0, light = 0] = [luminance(one), luminance(other)].sort((a, b) => a - b);
    return (light + 0.05) / (dark + 0.05);
  };

  it('is faint, yet seen in light and dark, also in the row on screen', () => {
    const own = css.slice(css.indexOf('.ended {'), css.indexOf('}', css.indexOf('.ended {')));
    const share = Number(/var\(--color-text-tertiary\) (\d+)%/.exec(own)?.[1]) / 100;
    const [ink, text, list] = ['color-text-tertiary', 'color-text', 'color-surface-muted'].map(
      token,
    ) as [[Rgb, Rgb], [Rgb, Rgb], [Rgb, Rgb]];
    // `--color-control`, which fills the row on screen.
    const filled = [over([0, 0, 0], 0.05, list[0]), over([255, 255, 255], 0.07, list[1])];
    for (const theme of [0, 1] as const) {
      for (const ground of [list[theme], filled[theme] as Rgb]) {
        const seen = contrast(over(ink[theme], share, ground), ground);
        expect(seen).toBeGreaterThanOrEqual(3);
        expect(seen).toBeLessThan(contrast(text[theme], ground) / 2);
      }
    }
  });
});
