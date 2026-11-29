import { act, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type {
  DaemonEvent,
  TeamInput,
  TeamJobEvent,
  TeamTranscript,
  TeamTranscriptQuery,
} from '@/ipc/types';
import { sampleSnapshot } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useJobTranscript } from './useJobTranscript';

const INPUT: TeamInput = { isLive: false, canContinue: true };

function event(seq: number): TeamJobEvent {
  return { seq, at: '2026-11-17T08:00:00Z', item: { kind: 'text', text: `e${seq}` } };
}

function range(from: number, to: number): TeamJobEvent[] {
  return Array.from({ length: Math.max(0, to - from + 1) }, (_, index) => event(from + index));
}

function Probe({ job, enabled = true }: { job: string; enabled?: boolean }) {
  const { state, input } = useJobTranscript(job, { enabled });
  return (
    <p data-testid="probe">
      {state ? `${state.status}:${state.events.map((each) => each.seq).join(',')}` : 'off'}
      {input?.canContinue ? ' continue' : ''}
    </p>
  );
}

/** A mock connection whose `team.transcript` holds events 1..last, and whose events we send. */
function setup(ui: React.ReactNode) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const held = { last: 3 };
  const queries: TeamTranscriptQuery[] = [];
  const listeners: ((event: DaemonEvent) => void)[] = [];
  const subscribe = connection.client.subscribe.bind(connection.client);
  vi.spyOn(connection.client, 'subscribe').mockImplementation((listener) => {
    listeners.push(listener);
    return subscribe(listener);
  });
  const call = connection.client.call.bind(connection.client);
  vi.spyOn(connection.client, 'call').mockImplementation((async (method: string, params: never) => {
    if (method !== 'team.transcript') return call(method as never, params);
    const query = params as TeamTranscriptQuery;
    queries.push(query);
    const events =
      query.after !== undefined ? range(query.after + 1, held.last) : range(1, held.last);
    return {
      job: query.job,
      events,
      next: held.last + 1,
      first: 1,
      hasEarlier: false,
      hasLater: false,
      input: INPUT,
    } satisfies TeamTranscript;
  }) as never);
  const send = (daemonEvent: DaemonEvent) =>
    act(() => {
      for (const listener of listeners) listener(daemonEvent);
    });
  return { ...renderWithProviders(ui, { connection }), held, queries, send };
}

describe('following a task’s transcript', () => {
  it('reads it, adds what comes live and fills a gap from the daemon', async () => {
    const { held, queries, send } = setup(<Probe job="t1" />);
    expect(await screen.findByText('ready:1,2,3 continue')).toBeVisible();
    held.last = 4;
    send({
      event: 'team.jobEvents',
      data: { job: 't1', events: [event(4)], next: 5, input: INPUT },
    });
    expect(screen.getByTestId('probe')).toHaveTextContent('ready:1,2,3,4');
    held.last = 7;
    send({
      event: 'team.jobEvents',
      data: { job: 't1', events: [event(7)], next: 8, input: INPUT },
    });
    await waitFor(() =>
      expect(screen.getByTestId('probe')).toHaveTextContent('ready:1,2,3,4,5,6,7'),
    );
    expect(queries[0]).toEqual({ job: 't1', limit: 400 });
    expect(queries).toContainEqual({ job: 't1', after: 4, limit: 1000 });
  });

  it('catches up after the event stream starts again', async () => {
    const { held, queries, send } = setup(<Probe job="t1" />);
    await screen.findByText(/ready:1,2,3/);
    held.last = 5;
    send({ event: 'snapshot', data: sampleSnapshot() });
    await waitFor(() => expect(screen.getByTestId('probe')).toHaveTextContent('ready:1,2,3,4,5'));
    expect(queries[queries.length - 1]).toEqual({ job: 't1', after: 3, limit: 1000 });
  });

  it('reads nothing while it is not wanted', async () => {
    const { queries } = setup(<Probe job="t1" enabled={false} />);
    expect(await screen.findByText('off')).toBeVisible();
    expect(queries).toEqual([]);
  });
});
