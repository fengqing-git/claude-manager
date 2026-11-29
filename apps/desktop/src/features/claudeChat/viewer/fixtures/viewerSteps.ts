// Driving a viewer in tests: opened from a log's snapshot, fed inputs one after another.
import type { ChatEventBatch } from '@/gen/proto';
import {
  applyViewerInput,
  type ChatViewer,
  createViewer,
  type ViewerInput,
  type ViewerStep,
} from '../chatViewer';
import type { DaemonLog } from './daemonLog';

export function opened(log: DaemonLog, newest?: number, earlier?: string) {
  return applyViewerInput(createViewer(log.chat), {
    kind: 'opened',
    opened: log.opened(newest, earlier),
  });
}

export function feed(viewer: ChatViewer, ...inputs: ViewerInput[]) {
  let current = viewer;
  const actions: ViewerStep['actions'][number][] = [];
  for (const input of inputs) {
    const step = applyViewerInput(current, input);
    current = step.viewer;
    actions.push(...step.actions);
  }
  return { viewer: current, actions };
}

export const events = (batch: ChatEventBatch): ViewerInput => ({ kind: 'events', batch });
export const ids = (viewer: ChatViewer) => viewer.entries.map((entry) => entry.item.id);
export const textOf = (viewer: ChatViewer, id: string) => {
  const body = viewer.entries.find((entry) => entry.item.id === id)?.item.body;
  return body?.kind === 'assistant' || body?.kind === 'thinking' ? body.text : null;
};
