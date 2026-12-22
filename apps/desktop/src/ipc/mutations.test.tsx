import { act, screen } from '@testing-library/react';
import { expect, it } from 'vitest';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { createMockConnection } from './mock';
import { useInstanceMutation } from './mutations';
import { useInstanceById } from './queries';
import type { InstanceView } from './types';

function Account() {
  const view = useInstanceById(ids.research);
  const { mutate, isSuccess } = useInstanceMutation('instance.update');
  if (!view) return null;
  const { environment, isTimezoneSettled } = view.instance;
  return (
    <button
      type="button"
      onClick={() => mutate({ id: ids.research, patch: { proxyId: ids.tokyo } })}
    >
      {environment.timezone} {isTimezoneSettled ? 'confirmed' : 'open'}{' '}
      {isSuccess ? 'answered' : 'waiting'}
    </button>
  );
}

type Answer = (first: InstanceView, now: InstanceView) => InstanceView;

it.each<[string, Answer]>([
  ['another time zone', (first) => first],
  [
    // Which leaves `updatedAt` as it was.
    'that the time zone is right already',
    (_, now) => ({ ...now, instance: { ...now.instance, isTimezoneSettled: false } }),
  ],
])('keeps %s when the answer to the change before arrives later', async (_, answerOf) => {
  const connection = createMockConnection({ live: false, latency: 0 });
  const original = connection.client.call.bind(connection.client);
  let arrive = () => {};
  const arrived = new Promise<void>((resolve) => {
    arrive = resolve;
  });
  connection.client.call = (async (method, params) => {
    const answer = await original(method, params);
    if (method !== 'instance.update') return answer;
    await arrived;
    const now = await original('instance.get', { instance: ids.research });
    return answerOf(answer as InstanceView, now);
  }) as typeof connection.client.call;
  const { user, unmount } = renderWithProviders(<Account />, { connection });
  await user.click(await screen.findByRole('button', { name: 'Asia/Taipei open waiting' }));

  // The background service finds out where the new proxy exits a moment later.
  const found = { name: 'Asia/Tokyo confirmed waiting' };
  await screen.findByRole('button', found, { timeout: 3000 });
  await act(async () => arrive());
  const button = await screen.findByRole('button', { name: /answered$/ });
  expect(button).toHaveTextContent('Asia/Tokyo confirmed');
  unmount();
});
