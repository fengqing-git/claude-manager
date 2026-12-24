// What came of opening or closing a folder's conversations, said once, when it is over. The page
// that asked for it may be gone by then.
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { accountTabHolding, endedTabHolding } from '@/features/claudeChat/history/historyActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { currentLanguage, i18n, languageTag } from '@/i18n';
import { formatList } from '@/lib/format';
import { showToast } from '@/ui/Toast';
import type { NotOpened, OpenEnd } from './openRun';
import type { Stays } from './unfinished';

const MAX_NAMES = 5;
const MAX_TITLE = 28;

/** Sentences one after another, as the language sets them apart. */
export function joinSentences(sentences: readonly string[]): string {
  return sentences.join(currentLanguage() === 'en' ? ' ' : '');
}

function clipped(title: string): string {
  const letters = [...title];
  return letters.length > MAX_TITLE ? `${letters.slice(0, MAX_TITLE - 1).join('')}…` : title;
}

function namesOf(ones: readonly NotOpened[]): string {
  const shown = ones.length > MAX_NAMES + 1 ? ones.slice(0, MAX_NAMES) : ones;
  const more = ones.length - shown.length;
  const names = shown.map(({ title }) => i18n.t('sidebar.bulk.quoted', { title: clipped(title) }));
  if (more > 0) names.push(i18n.t('sidebar.bulk.more', { count: more }));
  return formatList(names, languageTag(currentLanguage()));
}

export interface EndSubject {
  slot: number;
  /** The account's name. */
  account: string;
  /** The company manages its proxy, which is never called what the daemon calls it. */
  proxyHidden: boolean;
  /** Goes to the account's page, wherever the person is by then. */
  goToAccount(): void;
}

/** The tab one that did not open has by now: another once it was tried again there. */
function tabOf(slot: number, { session, tabId }: NotOpened): string | null {
  if (useTerminalStore.getState().tabs[tabId]) return tabId;
  return accountTabHolding(slot, session) ?? endedTabHolding(slot, session);
}

function headline({ stop, failed, opened }: OpenEnd, subject: EndSubject): string {
  const { account } = subject;
  switch (stop?.kind) {
    case 'person':
    case 'closing':
      return i18n.t('sidebar.bulk.end.stopped');
    case 'memory':
      return i18n.t(`sidebar.bulk.end.memory.${stop.of}`, { name: account });
    case 'refused':
      return describeAccountError(stop.error, subject, currentLanguage()).title;
    case 'accountDown':
    case 'accountFailed':
      return i18n.t(`sidebar.bulk.end.${stop.kind}`, { name: account });
    default:
      return failed.length > 0
        ? i18n.t('sidebar.bulk.end.failed', { count: failed.length })
        : i18n.t('sidebar.bulk.end.opened', { count: opened });
  }
}

/** Says how many opened, which ones did not, and why it stopped short. */
export function sayOpened(end: OpenEnd, subject: EndSubject): void {
  const { stop, failed, opened, left } = end;
  if (stop?.kind === 'closing') return;
  // All of them were opened by hand meanwhile.
  if (!stop && failed.length === 0 && opened === 0) return;
  const words: string[] = [];
  if (stop) words.push(i18n.t('sidebar.bulk.end.tally', { opened, left }));
  const broken = failed.filter(({ isSlow }) => !isSlow);
  const slow = failed.filter(({ isSlow }) => isSlow);
  if (broken.length > 0) words.push(i18n.t('sidebar.bulk.end.names', { names: namesOf(broken) }));
  // Their tabs only say that they start.
  if (slow.length > 0) words.push(i18n.t('sidebar.bulk.end.slow', { names: namesOf(slow) }));
  if (!stop && failed.length > 0 && opened > 0)
    words.push(i18n.t('sidebar.bulk.end.rest', { count: opened }));
  if (stop?.kind === 'memory' && stop.of === 'account')
    words.push(i18n.t('sidebar.bulk.end.raise'));
  if (stop?.kind === 'refused')
    words.push(describeAccountError(stop.error, subject, currentLanguage()).hint);
  const first = failed.find((one) => tabOf(subject.slot, one));
  const isWell = failed.length === 0 && (stop === null || stop.kind === 'person');
  showToast(
    {
      title: headline(end, subject),
      ...(words.length > 0 ? { description: joinSentences(words) } : {}),
      tone: !isWell ? 'warn' : stop ? 'neutral' : 'success',
      leavesBoxFree: true,
      ...(first
        ? {
            action: {
              label: i18n.t('sidebar.bulk.end.show'),
              onAction: () => {
                const tab = tabOf(subject.slot, first);
                if (tab) useTerminalStore.getState().activateTab(subject.slot, tab);
                subject.goToAccount();
              },
            },
          }
        : {}),
    },
    // It may take minutes, with the person elsewhere: what went wrong waits to be read.
    isWell ? {} : { timeout: 0 },
  );
}

export function sayAllOpen(name: string): void {
  showToast({ title: i18n.t('sidebar.bulk.end.allOpen', { name }) });
}

export function sayClosed(count: number, stays: Stays): void {
  if (count === 0) return;
  showToast({
    title: i18n.t('sidebar.bulk.closing.closed', { count }),
    ...(stays === 'none'
      ? {}
      : { description: i18n.t(`sidebar.bulk.closing.closedStays.${stays}`) }),
    tone: 'success',
  });
}
