import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '../index';
import { command, openTab, send } from './tabTestKit';

let connection: MockConnection;

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  await vi.advanceTimersByTimeAsync(0);
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

const pass = (milliseconds: number) => vi.advanceTimersByTimeAsync(milliseconds);

it('opens sub-sessions once a message names them, and switches them to its own model', async () => {
  const { chat } = await openTab(connection);
  await pass(1000);
  const models = () => connection.client.call('chat.subSessionModels', { chat });
  const switchAll = async () => {
    const answer = connection.client.call('chat.switchSubSessions', { chat });
    await pass(1000);
    return (await answer).sessions.map(({ outcome, reason }) => reason ?? outcome);
  };
  expect(await models()).toEqual({ open: 0, others: 0 });

  await command(connection, chat, send('開幾段子對話分頭做'));
  await pass(5000);
  expect(await models()).toEqual({ open: 4, others: 4 });
  expect(await switchAll()).toEqual(['switched', 'waiting', 'switched', 'noFast']);
  // One waits for its turn to end, one has fast mode on, which the model has not.
  expect(await models()).toEqual({ open: 4, others: 1 });
  await pass(30_000);
  expect(await switchAll()).toEqual(['already', 'already', 'already', 'noFast']);

  await command(connection, chat, { kind: 'setModel', model: 'fable' });
  await pass(1000);
  expect(await models()).toEqual({ open: 4, others: 3 });
  expect(await switchAll()).toEqual(['switched', 'switched', 'switched', 'already']);
});
