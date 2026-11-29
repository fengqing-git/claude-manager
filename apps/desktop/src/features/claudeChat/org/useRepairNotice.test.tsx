import { act, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { useOrgNoticeStore } from './orgNoticeStore';
import { EMPTY_ORG_STATUS, type MarketplaceState } from './orgStatus';
import { useRepairNotice } from './useRepairNotice';

const TAB = 'tab';
const OTHER = 'other';
const REPAIRED = '外掛目錄的內容被改動過，已重新安裝。';

function Listener({ tabId = TAB }: { tabId?: string }) {
  useRepairNotice(tabId);
  return <span>listening to {tabId}</span>;
}

/** Draws the view of a tab, as coming back to it from the terminal or another tab does. */
async function listen(tabId = TAB) {
  const view = renderWithProviders(<Listener tabId={tabId} />);
  await screen.findByText(`listening to ${tabId}`);
  return view;
}

/** A session of the tab whose bridge reported this of the plugin's folder. */
const session = (marketplace: MarketplaceState | null, tabId = TAB) =>
  act(() => {
    useChatStore.setState((state) => ({
      chats: {
        ...state.chats,
        [tabId]: { ...INITIAL_CHAT, org: { ...EMPTY_ORG_STATUS, marketplace } },
      },
    }));
  });

const toasts = () => screen.queryAllByText(REPAIRED).length;

beforeEach(() => {
  useChatStore.setState({ chats: {} });
  useOrgNoticeStore.setState({ tabs: {} });
});
afterEach(() => toastQueue.clear());

describe('useRepairNotice', () => {
  it('says once that the plugin folder was reinstalled', async () => {
    session('repaired');
    const first = await listen();
    expect(await screen.findByText(REPAIRED)).toBeInTheDocument();
    expect(toasts()).toBe(1);
    first.unmount();
    act(() => toastQueue.clear());

    await listen();
    expect(toasts()).toBe(0);
  });

  it.each<MarketplaceState | null>(['installed', 'current', 'unavailable', null])(
    'says nothing when the folder is %s',
    async (marketplace) => {
      session(marketplace);
      await listen();
      expect(toasts()).toBe(0);
    },
  );

  it('says nothing for a tab without a chat', async () => {
    await listen('closed');
    expect(toasts()).toBe(0);
  });

  it('says it again for a later session that finds the folder changed once more', async () => {
    session('repaired');
    await listen();
    expect(await screen.findByText(REPAIRED)).toBeInTheDocument();
    act(() => toastQueue.clear());

    session('current');
    expect(toasts()).toBe(0);
    session('repaired');
    expect(await screen.findByText(REPAIRED)).toBeInTheDocument();
    expect(toasts()).toBe(1);
  });

  it('tells each tab of its own session, the same words showing once', async () => {
    session('repaired');
    session('repaired', OTHER);
    const both = renderWithProviders(
      <>
        <Listener />
        <Listener tabId={OTHER} />
      </>,
    );
    await screen.findAllByText(REPAIRED);
    expect(toasts()).toBe(1);
    both.unmount();
    act(() => toastQueue.clear());

    // Each tab's news was taken: neither tells it again.
    await listen();
    await listen(OTHER);
    expect(toasts()).toBe(0);
  });
});
