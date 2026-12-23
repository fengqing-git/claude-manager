// How a switch of a conversation's sub-sessions came out, as one toast. What did not come out
// leads, with why; the ones that only wait for their turn to end come last.
import type { TFunction } from 'i18next';
import type { SubSessionSwitch } from '@/gen/proto';
import { unbroken } from '@/lib/format';
import { nestQuotes, wrapperIn } from '@/lib/quotes';
import type { ToastMessage } from '@/ui/Toast';

/** What the conversation runs with, by the names its menu shows. */
export interface RunsOn {
  model: string;
  /** Null for a model that takes none. */
  effort: string | null;
}

type Rows = readonly SubSessionSwitch[];

const MAX_TITLE = 28;
const MAX_SAID = 160;

export const targetOf = ({ model, effort }: RunsOn): string =>
  unbroken(effort ? `${model} · ${effort}` : model);

function clipped(text: string, max: number): string {
  const letters = [...text.replace(/\s+/g, ' ').trim()];
  return letters.length > max ? `${letters.slice(0, max - 1).join('')}…` : letters.join('');
}

/** Why one did not get all it was to; '' where nobody said. */
function reasonOf({ reason, said }: SubSessionSwitch, t: TFunction): string {
  if (!reason || reason === 'unknown') return '';
  const words = reason === 'refused' && said ? clipped(said, MAX_SAID) : '';
  if (words) return t('subSession.switch.reason.refusedSaid', { said: words });
  return t(`subSession.switch.reason.${reason}`);
}

/** The reason they all share, else the first one's, beside its title. */
function whyOf(rows: Rows, t: TFunction): string {
  const reasons = rows.map((row) => reasonOf(row, t));
  const at = reasons.findIndex((reason) => reason !== '');
  const reason = reasons[at] ?? '';
  const title = clipped(rows[at]?.title ?? '', MAX_TITLE);
  const isShared = rows.length > 1 && reasons.every((one) => one === reason);
  if (isShared || title === '') return reason;
  const wrapper = wrapperIn(t('chat.model.subSessions.why', { title: '', reason: '' }));
  return t('chat.model.subSessions.why', { title: nestQuotes(title, wrapper), reason });
}

export function switchWords(rows: Rows, runsOn: RunsOn, t: TFunction): ToastMessage {
  const those = (...outcomes: SubSessionSwitch['outcome'][]) =>
    rows.filter((row) => outcomes.includes(row.outcome));
  const target = targetOf(runsOn);
  const model = unbroken(runsOn.model);
  const more = (key: 'moreWaiting' | 'moreModelOnly', { length: count }: Rows) =>
    count > 0 ? t(`chat.model.subSessions.${key}`, { count }) : '';
  const say = (tone: ToastMessage['tone'], title: string, ...parts: string[]): ToastMessage => {
    const said = parts.filter((part) => part !== '');
    if (said.length === 0) return { tone, title };
    // Claude Code's own words may end with a full stop already.
    const description = said.reduce((before, next) =>
      t('chat.model.subSessions.joined', { first: before.replace(/[.。]$/, ''), next }),
    );
    return { tone, title, description };
  };

  const failed = those('failed', 'unknown');
  const modelOnly = those('modelOnly');
  const waiting = those('waiting');
  const { length: done } = those('switched');
  if (failed.length > 0) {
    return say(
      'warn',
      t('chat.model.subSessions.failed', { count: failed.length, target }),
      whyOf(failed, t),
      more('moreModelOnly', modelOnly),
      more('moreWaiting', waiting),
    );
  }
  if (modelOnly.length > 0) {
    return say(
      'warn',
      t('chat.model.subSessions.modelOnly', { count: modelOnly.length, model }),
      whyOf(modelOnly, t),
      more('moreWaiting', waiting),
    );
  }
  if (done > 0) {
    const title = t('chat.model.subSessions.done', { count: done, target });
    return say('success', title, more('moreWaiting', waiting));
  }
  if (waiting.length > 0) {
    return say('neutral', t('chat.model.subSessions.waiting', { count: waiting.length, target }));
  }
  const isSame = those('already').length > 0;
  return say('neutral', t(`chat.model.subSessions.${isSame ? 'already' : 'none'}`, { target }));
}

/** For a switch that was turned down before any of them was asked. */
export const refusedWords = (runsOn: RunsOn, t: TFunction): ToastMessage => ({
  tone: 'warn',
  title: t('chat.model.subSessions.error', { target: targetOf(runsOn) }),
});

/** For one nobody heard the end of: some may have switched, and the menu counts those that did not. */
export const unheardWords = (runsOn: RunsOn, t: TFunction): ToastMessage => ({
  tone: 'warn',
  title: t('chat.model.subSessions.unheard'),
  description: t('chat.model.subSessions.unheardDetail', { target: targetOf(runsOn) }),
});
