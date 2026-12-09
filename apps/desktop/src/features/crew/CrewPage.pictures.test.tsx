// Pictures in 駕駛員's boxes: a new goal's, an idle or waiting goal's, and a live one's
// (docs/crew.md, 圖片).
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { forgetDraft } from '@/features/claudeChat/draft/draftStore';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MockConnection } from '@/ipc/mock';
import { goalIds } from '@/ipc/mock/crew';
import type { CrewGoal } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from './CrewPage';
import { clearSaid } from './chat/outbox';
import { leadChatKey } from './chat/watchedChat';
import { crewMock, findLead } from './crewTestKit';

const PNG = Uint8Array.from(
  atob(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
  ),
  (char) => char.charCodeAt(0),
);
const picture = (name = 'x.png', type = 'image/png') => new File([PNG], name, { type });
const PHOTO = '相片預覽';

let connection: MockConnection | null = null;

beforeEach(() => {
  localStorage.removeItem('cm:crew-place');
  URL.createObjectURL = vi.fn(() => 'blob:preview');
  URL.revokeObjectURL = vi.fn();
});
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  clearSaid(goalIds.signIn);
  forgetDraft(leadChatKey(goalIds.signIn));
  connection?.dispose();
  connection = null;
});

function open(
  route: string,
  prepare?: (goal: CrewGoal, crew: ReturnType<typeof crewMock>['crew']) => void,
) {
  const { connection: made, crew } = crewMock();
  connection = made;
  prepare?.(crew.goal(goalIds.signIn), crew);
  const rendered = renderWithProviders(<CrewPage />, {
    path: route,
    route: '/team',
    connection: made,
  });
  const call = vi.spyOn(made.client, 'call');
  const sent = (method: string) =>
    call.mock.calls.filter(([name]) => name === method).map(([, params]) => params);
  return { ...rendered, crew, call, sent };
}

async function newGoal() {
  const opened = open('/team?goal=new');
  const box = await screen.findByRole('textbox', { name: '跟駕駛員說新目標' });
  return { ...opened, box };
}

async function onGoal(prepare?: Parameters<typeof open>[1]) {
  const opened = open(`/team?goal=${goalIds.signIn}`, prepare);
  const lead = await findLead();
  const box = await within(lead).findByRole('textbox', { name: /^跟駕駛員說話/ });
  return { ...opened, lead, box };
}

const paste = (box: HTMLElement, files: readonly File[]) =>
  fireEvent.paste(box, { clipboardData: { files } });

describe('pictures of a new goal', () => {
  it('are pasted into its box and go with its first message', async () => {
    const { box, user, sent } = await newGoal();
    paste(box, [picture('a.png'), picture('b.png')]);
    expect(await screen.findAllByRole('img', { name: PHOTO })).toHaveLength(2);
    await user.click(screen.getAllByRole('button', { name: '移除相片' })[0] as HTMLElement);
    expect(screen.getAllByRole('img', { name: PHOTO })).toHaveLength(1);
    await user.type(box, '照這張圖改{Enter}');
    await waitFor(() =>
      expect(sent('crew.startGoal')).toMatchObject([
        { text: '照這張圖改', images: [expect.any(String)] },
      ]),
    );
    expect(sent('crew.addImage')).toMatchObject([{ data: btoa(String.fromCharCode(...PNG)) }]);
    const lead = await findLead('照這張圖改');
    expect(within(lead).queryByRole('img', { name: PHOTO })).toBeNull();
  });

  it('go without words too, and stay in the box when they are refused', async () => {
    const { box, call, sent } = await newGoal();
    paste(box, [picture()]);
    await screen.findByRole('img', { name: PHOTO });
    call.mockImplementationOnce(() =>
      Promise.reject(new DaemonError(apiError('invalid_request', 'no', { field: 'data' }))),
    );
    fireEvent.keyDown(box, { key: 'Enter' });
    await waitFor(() => expect(toastQueue.visibleToasts.length).toBeGreaterThan(0));
    expect(screen.getByRole('img', { name: PHOTO })).toBeInTheDocument();
    expect(sent('crew.startGoal')).toEqual([]);
    fireEvent.keyDown(box, { key: 'Enter' });
    await waitFor(() => expect(sent('crew.startGoal')).toMatchObject([{ text: '' }]));
  });

  it('are screened for their type, size and number', async () => {
    const { box } = await newGoal();
    paste(box, [picture('a.tiff', 'image/tiff')]);
    expect(await screen.findByText('只能附 PNG、JPEG、GIF 或 WebP 圖片')).toBeInTheDocument();
    expect(screen.queryByRole('img', { name: PHOTO })).toBeNull();
    const large = picture('big.png');
    Object.defineProperty(large, 'size', { value: 9 * 1024 * 1024 });
    paste(box, [large]);
    expect(await screen.findByText('相片超過 8 MB')).toBeInTheDocument();
    paste(
      box,
      Array.from({ length: 6 }, (_, at) => picture(`${at}.png`)),
    );
    expect(await screen.findByText('一則訊息最多 5 張相片')).toBeInTheDocument();
    expect(screen.getAllByRole('img', { name: PHOTO })).toHaveLength(5);
  });
});

describe('pictures for a goal', () => {
  it.each([
    ['idle', (goal: CrewGoal) => Object.assign(goal, { state: 'idle', chat: undefined })],
    [
      'waiting',
      (goal: CrewGoal) =>
        Object.assign(goal, {
          state: 'waiting',
          waiting: { reason: 'no_lead' },
          chat: undefined,
        }),
    ],
    ['live', () => {}],
  ] as const)('go to one that is %s', async (_state, prepare) => {
    const { box, user, sent, lead } = await onGoal((goal) => void prepare(goal));
    paste(box, [picture()]);
    await within(lead).findByRole('img', { name: PHOTO });
    await user.type(box, '像這樣{Enter}');
    await waitFor(() =>
      expect(sent('crew.sendGoal')).toMatchObject([
        { goal: goalIds.signIn, text: '像這樣', images: [expect.any(String)] },
      ]),
    );
    expect(sent('crew.addImage')).toMatchObject([{ job: goalIds.signIn }]);
    expect(box).toHaveValue('');
    expect(within(lead).queryByRole('img', { name: PHOTO })).toBeNull();
  });

  it('wait with their message while nobody can take it', async () => {
    const { box, lead } = await onGoal((goal) =>
      Object.assign(goal, { state: 'waiting', waiting: { reason: 'no_lead' }, chat: undefined }),
    );
    paste(box, [picture('a.png'), picture('b.png')]);
    await within(lead).findAllByRole('img', { name: PHOTO });
    fireEvent.keyDown(box, { key: 'Enter' });
    const queue = await within(lead).findByRole('region', { name: '還沒讀的訊息' });
    expect(queue).toHaveTextContent('2 張');
  });

  it('come back into the box when they are refused', async () => {
    const { box, call, lead, user } = await onGoal();
    paste(box, [picture()]);
    await within(lead).findByRole('img', { name: PHOTO });
    await user.type(box, '看');
    call.mockImplementationOnce(() =>
      Promise.reject(new DaemonError(apiError('invalid_request', 'no', { field: 'data' }))),
    );
    fireEvent.keyDown(box, { key: 'Enter' });
    await waitFor(() => expect(box).toHaveValue('看'));
    expect(within(lead).getByRole('img', { name: PHOTO })).toBeInTheDocument();
  });

  it('are read from a drop that hands over paths alone', async () => {
    const { lead, sent, box } = await onGoal();
    const host = connection?.host;
    if (!host) throw new Error('no host');
    vi.spyOn(host, 'readDroppedImage').mockResolvedValue(new Blob([PNG]));
    host.simulateFileDrop([
      { path: '/Users/me/a.png', file: null, name: 'a.png' },
      { path: '/Users/me/a.txt', file: null, name: 'a.txt' },
    ]);
    await within(lead).findByRole('img', { name: PHOTO });
    expect(await screen.findByText('只能附 PNG、JPEG、GIF 或 WebP 圖片')).toBeInTheDocument();
    fireEvent.keyDown(box, { key: 'Enter' });
    await waitFor(() => expect(sent('crew.sendGoal')).toHaveLength(1));
  });
});
