import { act, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { FindRevealContext } from '@/features/claudeChat/find/findReveal';
import type { Language } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AnsweredLine } from './AnsweredLine';

const QUESTION = '登入失敗時，回 403 還是 404？';
const LINE = `回答：${QUESTION}`;

/** Lays the line out by numbers: its room, and what its words take on one line. */
const laid = { room: 300, words: 900 };
let resized: (() => void)[] = [];

function layOut(room: number, words: number) {
  Object.assign(laid, { room, words });
  const isWords = (element: Element) => element.parentElement?.className.includes('clip') === true;
  const isOpen = (element: Element) => element.parentElement?.hasAttribute('data-open') === true;
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const width = isWords(this)
      ? Math.min(laid.words, isOpen(this) ? laid.room : Infinity)
      : laid.room;
    return { width } as DOMRect;
  });
  vi.spyOn(Element.prototype, 'getClientRects').mockImplementation(function (this: Element) {
    const lines = isWords(this) && isOpen(this) ? Math.ceil(laid.words / laid.room) : 1;
    return Array(lines).fill({}) as unknown as DOMRectList;
  });
  vi.stubGlobal(
    'ResizeObserver',
    class {
      constructor(callback: () => void) {
        resized.push(callback);
      }
      observe() {}
      disconnect() {}
    },
  );
}

const resize = (room: number) =>
  act(() => {
    laid.room = room;
    for (const callback of resized) callback();
  });

afterEach(() => {
  resized = [];
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it('says what the words under it answer, with nothing to press where all of it shows', async () => {
  layOut(300, 300);
  renderWithProviders(<AnsweredLine question={QUESTION} />);
  expect((await screen.findByText(LINE)).closest('p')).not.toBeNull();
  expect(screen.queryByRole('button')).toBeNull();
});

it.each<[Language, string]>([
  ['zh-TW', `回答：${QUESTION}`],
  ['zh-CN', `回答：${QUESTION}`],
  ['en', `Answer to: ${QUESTION}`],
  ['ja', `質問への回答：${QUESTION}`],
])('says it in the language of the app: %s', async (language, words) => {
  renderWithProviders(<AnsweredLine question={QUESTION} />, { language });
  expect(await screen.findByText(words)).toBeInTheDocument();
});

it('opens to the whole of a question longer than its line, and folds again', async () => {
  layOut(300, 300.4);
  const { user } = renderWithProviders(<AnsweredLine question={QUESTION} />);
  // Its name is the whole, though the eye sees the start of it alone.
  const line = await screen.findByRole('button', { name: LINE });
  expect(line).toHaveAttribute('aria-expanded', 'false');
  const clip = screen.getByText(LINE).parentElement;
  expect(clip).not.toHaveAttribute('data-open');
  await user.click(line);
  expect(line).toHaveAttribute('aria-expanded', 'true');
  expect(clip).toHaveAttribute('data-open');
  // By the keyboard too, which stays where it is.
  line.focus();
  await user.keyboard('{Enter}');
  expect(line).toHaveFocus();
  expect(line).toHaveAttribute('aria-expanded', 'false');
  expect(clip).not.toHaveAttribute('data-open');
});

it('can be opened, and folded, as long as its room is too narrow for it', async () => {
  layOut(300, 250);
  const { user } = renderWithProviders(<AnsweredLine question={QUESTION} />);
  await screen.findByText(LINE);
  expect(screen.queryByRole('button')).toBeNull();
  resize(200);
  await user.click(screen.getByRole('button', { name: LINE }));
  // Opened, it takes two lines; in more room one again, where nothing is left to fold.
  resize(240);
  expect(screen.getByRole('button', { name: LINE })).toHaveAttribute('aria-expanded', 'true');
  resize(300);
  expect(screen.queryByRole('button')).toBeNull();
  expect(screen.getByText(LINE)).toBeInTheDocument();
});

it('opens where a find lands in its row', async () => {
  layOut(300, 900);
  const found = (itemId: string) => (
    <FindRevealContext value={{ itemId, serial: 1 }}>
      <AnsweredLine id="m1" question={QUESTION} />
    </FindRevealContext>
  );
  const { unmount } = renderWithProviders(found('m2'));
  const line = await screen.findByRole('button', { name: LINE });
  expect(line).toHaveAttribute('aria-expanded', 'false');
  unmount();
  renderWithProviders(found('m1'));
  const opened = await screen.findByRole('button', { name: LINE });
  expect(opened).toHaveAttribute('aria-expanded', 'true');
});
