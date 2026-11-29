import { act, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from '../ChatView';
import { INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import type { BridgeMessage, ChatEvent } from '../protocol';
import { HoldFollowingContext } from '../transcript/holdFollowing';
import { CompanyAnnouncement } from './CompanyAnnouncement';

const TAB = 'tab';
const RULES = '公司 AI 使用規範：\n1. 不得把客戶資料貼給 AI。\n2. AI 產出的程式碼要經人工審查。';
const FROM_ORGANIZATION = '來自組織的公告';

const event = (value: ChatEvent): BridgeMessage => ({ type: 'event', event: value });
const receive = (...messages: BridgeMessage[]) =>
  act(() => {
    for (const message of messages) useChatStore.getState().receive(TAB, message);
  });
const announce = (texts: string[], isFromOrganization = true) =>
  receive(event({ kind: 'company_announcements', texts, isFromOrganization }));

/** Makes every announcement's body measure as `content` tall in a box `shown` tall. */
function measure(content: number, shown: number) {
  vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(content);
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(shown);
}

beforeEach(() => {
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat' } } });
});
afterEach(() => vi.restoreAllMocks());

describe('CompanyAnnouncement', () => {
  it('draws nothing while the settings announce nothing', async () => {
    renderWithProviders(
      <>
        <CompanyAnnouncement tabId={TAB} />
        <p>after</p>
      </>,
    );
    await screen.findByText('after');
    expect(screen.queryByRole('region')).toBeNull();
  });

  it('shows the organization’s words as plain text, line breaks kept', async () => {
    const markup = '<img src=x onerror="alert(1)"><b>**bold**</b> [link](https://example.com)';
    announce([RULES, markup]);
    const { container } = renderWithProviders(<CompanyAnnouncement tabId={TAB} />);
    const card = await screen.findByRole('region', { name: FROM_ORGANIZATION });
    expect(within(card).getByRole('heading', { name: FROM_ORGANIZATION })).toBeInTheDocument();
    const paragraphs = card.querySelectorAll('p');
    expect([...paragraphs].map((paragraph) => paragraph.textContent)).toEqual([RULES, markup]);
    expect(container.querySelector('img, b, a')).toBeNull();
    // Each finds its own direction, so a right-to-left announcement reads as written.
    expect([...paragraphs].every((paragraph) => paragraph.dir === 'auto')).toBe(true);
  });

  it('is simply an announcement when only the person’s own settings hold it', async () => {
    announce(['Welcome to Acme'], false);
    renderWithProviders(<CompanyAnnouncement tabId={TAB} />);
    expect(await screen.findByRole('region', { name: '公告' })).toHaveTextContent(
      'Welcome to Acme',
    );
  });

  it('offers no fold when the whole text fits', async () => {
    measure(100, 140);
    announce([RULES]);
    renderWithProviders(<CompanyAnnouncement tabId={TAB} />);
    await screen.findByRole('region', { name: FROM_ORGANIZATION });
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('shows the start of a long one until asked for all of it, and folds it again', async () => {
    measure(600, 140);
    announce([RULES]);
    const { user } = renderWithProviders(<CompanyAnnouncement tabId={TAB} />);
    const more = await screen.findByRole('button', { name: '顯示全文' });
    const body = document.getElementById(more.getAttribute('aria-controls') ?? '');
    expect(more).toHaveAttribute('aria-expanded', 'false');
    expect(body).toHaveAttribute('data-clamped');

    await user.click(more);
    const less = screen.getByRole('button', { name: '收合' });
    expect(less).toHaveAttribute('aria-expanded', 'true');
    expect(body).not.toHaveAttribute('data-clamped');

    // The same button folds it again, and the keyboard stays on it.
    await user.keyboard('{Enter}');
    expect(screen.getByRole('button', { name: '顯示全文' })).toHaveFocus();
    expect(body).toHaveAttribute('data-clamped');
  });

  it('holds the conversation where the person reads as it opens, not as it folds', async () => {
    measure(600, 140);
    announce([RULES]);
    const hold = vi.fn();
    const { user } = renderWithProviders(
      <HoldFollowingContext.Provider value={hold}>
        <CompanyAnnouncement tabId={TAB} />
      </HoldFollowingContext.Provider>,
    );
    await user.click(await screen.findByRole('button', { name: '顯示全文' }));
    expect(hold).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: '收合' }));
    expect(hold).toHaveBeenCalledTimes(1);
  });

  it('starts new words folded', async () => {
    measure(600, 140);
    announce([RULES]);
    const { user } = renderWithProviders(<CompanyAnnouncement tabId={TAB} />);
    await user.click(await screen.findByRole('button', { name: '顯示全文' }));
    announce([`${RULES}\n3. 新增的一條。`]);
    expect(screen.getByRole('button', { name: '顯示全文' })).toHaveAttribute(
      'aria-expanded',
      'false',
    );
  });
});

describe('the announcement in the chat view', () => {
  async function view() {
    renderWithProviders(<ChatView tabId={TAB} folder="app" />);
    return screen.findByRole('region', { name: 'Claude 對話' });
  }

  it('stands under the first page’s question, and keeps it the first page', async () => {
    const chat = await view();
    announce([RULES]);
    const greeting = within(chat).getByRole('heading', { name: '今天要做什麼？' });
    const card = within(chat).getByRole('region', { name: FROM_ORGANIZATION });
    expect(greeting.compareDocumentPosition(card) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(within(chat).queryByRole('log')).toBeNull();
  });

  it('opens the conversation once, above its first message, and outside what Claude was told', async () => {
    const chat = await view();
    announce([RULES]);
    receive(
      event({ kind: 'user', text: '修正登入逾時', origin: 'composer', images: 0 }),
      event({ kind: 'turn_start', turn: 't1' }),
    );
    expect(within(chat).queryByRole('heading', { name: '今天要做什麼？' })).toBeNull();
    const cards = within(chat).getAllByRole('region', { name: FROM_ORGANIZATION });
    expect(cards).toHaveLength(1);
    const log = within(chat).getByRole('log');
    expect(within(log).queryByText(/公司 AI 使用規範/)).toBeNull();
    const [card] = cards;
    // Among the conversation's cards, whose headings are a level up from the first page's.
    expect(within(card as HTMLElement).getByRole('heading', { level: 3 })).toHaveTextContent(
      FROM_ORGANIZATION,
    );
    expect(card?.compareDocumentPosition(within(log).getByText('修正登入逾時')) ?? 0).toBe(
      Node.DOCUMENT_POSITION_FOLLOWING,
    );
  });

  it('follows the settings: changed, then gone', async () => {
    const chat = await view();
    announce([RULES]);
    announce(['新的規範'], true);
    expect(within(chat).getByRole('region', { name: FROM_ORGANIZATION })).toHaveTextContent(
      '新的規範',
    );
    announce([]);
    expect(within(chat).queryByRole('region', { name: FROM_ORGANIZATION })).toBeNull();
  });
});
