// What Claude asks the app itself on a tab on the daemon's engine (`appRequest`): its sub-sessions,
// a message for one, or to start one, whose card the app draws. The app's sub-session rules
// decide, as for its own bridge (`subSession/`); each request is taken once, though every watch
// brings again the ones not answered yet.
import type { ChatAppRequest } from '@/ipc/types';
import {
  dropAsked,
  takeStartRequest,
  takeAppRequest as takeSubSessionRequest,
} from '../subSession/subSessionActions';
import { putStart } from './daemonState';
import { changeDaemonChat } from './daemonStore';

const taken = new Map<string, Set<string>>();

function isTaken(tabId: string, id: string): boolean {
  return taken.get(tabId)?.has(id) === true;
}

function noteTaken(tabId: string, id: string): void {
  const ids = taken.get(tabId) ?? new Set<string>();
  ids.add(id);
  taken.set(tabId, ids);
}

export function forgetAppRequests(tabId: string): void {
  taken.delete(tabId);
}

export function takeAppRequest(tabId: string, request: ChatAppRequest): void {
  const { id, kind, input, isWithdrawn } = request;
  if (kind === 'startSession') {
    changeDaemonChat(tabId, (state) => putStart(state, id, input, isWithdrawn));
    if (isWithdrawn) dropAsked(tabId, id);
    else if (!isTaken(tabId, id)) takeStartRequest(tabId, id, input);
  } else if (!isWithdrawn && !isTaken(tabId, id)) {
    if (kind === 'sessions') takeSubSessionRequest(tabId, id, 'sessions', input);
    // One of a kind this app does not know waits, as it would with no desktop at all.
    else if (kind === 'sessionMessage') takeSubSessionRequest(tabId, id, 'session_message', input);
    else return;
  }
  noteTaken(tabId, id);
}
