// What the conversation says of messages that may have gone as the connection dropped under them:
// of the box's own, which is in the box again (`ComposerDraft.unsure`), and of what a button sent,
// which only its notice holds.
import type { Went } from '../draft/draftStore';
import type { DaemonChatState, LocalNotice } from './daemonState';
import { withNotice } from './daemonState';
import type { NotSent } from './notSent';

const UNSURE: NotSent = 'unsure';
const STILL_UNSURE: NotSent = 'unsureStill';
const UNSURE_PRESS: NotSent = 'unsurePress';

/** Of the box's message: what a button sent has `went` of its own. */
function isOfBox({ code, detail, went }: LocalNotice): boolean {
  const isUnsure = detail === UNSURE || detail === STILL_UNSURE;
  return code === 'submit_failed' && isUnsure && !went;
}

/** What became of the box's message is known: its notice says why it did not go, or goes. */
export function settleBoxNotice(state: DaemonChatState, why: NotSent | null): DaemonChatState {
  if (!state.notices.some(isOfBox)) return state;
  const notices = state.notices.flatMap((notice) => {
    if (!isOfBox(notice)) return [notice];
    return why === null ? [] : [{ ...notice, detail: why }];
  });
  return { ...state, notices };
}

/** Says that the box's message may have gone: once, however often it is sent. */
export function noteUnsure(state: DaemonChatState): DaemonChatState {
  if (state.notices.some((notice) => isOfBox(notice) && notice.detail === UNSURE)) return state;
  return withNotice(settleBoxNotice(state, null), { code: 'submit_failed', detail: UNSURE });
}

/** What buttons sent and may have gone. */
export function pressesOf(state: DaemonChatState | null): readonly Went[] {
  return state?.notices.flatMap(({ went }) => (went ? [went] : [])) ?? [];
}

/** What became of it is known, or never will be: its notice says so, or goes. */
export function settlePress(
  state: DaemonChatState,
  { key }: Went,
  why: NotSent | null,
): DaemonChatState {
  if (!pressesOf(state).some((went) => went.key === key)) return state;
  const notices = state.notices.flatMap((notice) => {
    if (notice.went?.key !== key) return [notice];
    if (why === STILL_UNSURE) return [{ ...notice, detail: why }];
    const { went: _known, ...told } = notice;
    return why === null ? [] : [{ ...told, detail: why }];
  });
  return { ...state, notices };
}

/** Says that what a button sent may have gone. */
export function notePress(state: DaemonChatState, went: Went): DaemonChatState {
  const settled = settlePress(state, went, null);
  return withNotice(settled, { code: 'submit_failed', detail: UNSURE_PRESS, went });
}
