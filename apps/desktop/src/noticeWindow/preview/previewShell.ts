import type { SubSessionRefusal } from '@/gen/proto';
import { isLanguage } from '@/i18n/language';
import { DaemonError } from '@/ipc/errors';
import type { DeskNotice } from '@/ipc/types';
import type { Box, NoticeLook, NoticeShell } from '../shell/shell';
import { FakeShell } from '../testing/fakeShell';
import { paintDesktop } from './desktop';
import { samplesOf } from './samples';
import { TEXTS } from './texts';

// Development only: the window in a plain browser, over a drawn desktop.
//
//   notice.html?lang=zh-TW&theme=dark&show=ask,command,done
//
// `show` names samples (preview/samples.ts); `many=40` adds that many more. `operated`, `offline`
// and `failing=<reason>` show those states, and `delay` is how long an answer takes, in ms.
// `starting` is how long a sub-session then takes to start, or, with `refusal=<reason>`, to be
// refused; `reveal` has every card come with its content hidden, and show it after so long.

const DEFAULT = 'ask,command,done,plugin,quota';

/** What the daemon leaves of a notice whose content may not show. */
const HIDDEN: Partial<DeskNotice> = {
  body: { kind: 'hidden' },
  answer: undefined,
  canAllow: false,
  openFor: 'contentHidden',
};

export function previewShell(params: URLSearchParams, look: NoticeLook): NoticeShell {
  const language = isLanguage(look.language) ? look.language : 'zh-TW';
  const samples = samplesOf(TEXTS[language]);
  const shown = (params.get('show') ?? DEFAULT).split(',').flatMap((id) => samples[id] ?? []);
  const base = samples.done ?? shown[0];
  const extra = Array.from({ length: Number(params.get('many') ?? 0) }, (_, index) => ({
    ...(base as (typeof shown)[number]),
    id: `more-${index}`,
  }));
  const shell = new FakeShell([...shown, ...extra], look);
  shell.isOperated = params.has('operated');
  shell.isConnected = !params.has('offline');
  const failing = params.get('failing');
  const delay = Number(params.get('delay') ?? 500);
  const starting = Number(params.get('starting') ?? 100);
  const refusal = params.get('refusal') as SubSessionRefusal | null;

  if (params.has('reveal')) {
    const whole = shell.notices;
    shell.notices = whole.map((notice) => ({ ...notice, ...HIDDEN }));
    window.setTimeout(() => shell.give(whole), Number(params.get('reveal')));
  }

  const settle = async (id: string | undefined) => {
    await new Promise((resolve) => window.setTimeout(resolve, delay));
    if (failing) {
      throw new DaemonError({ code: 'busy', message: failing, params: { reason: failing } });
    }
    const answered = shell.notices.find((notice) => notice.id === id);
    const left = shell.notices.filter((notice) => notice.id !== id);
    const isStart = answered?.body.kind === 'subSession';
    const why = { why: 'answered', ...(isStart && refusal ? { refusal } : {}) } as const;
    const wait = isStart ? starting : 100;
    window.setTimeout(() => shell.give(left, id ? [{ id, ...why }] : []), wait);
    return { outcome: 'done' };
  };
  shell.answer('chat.command', (given) => {
    const { action } = given as { action: { card?: string } };
    return settle(action.card);
  });
  shell.answer('crew.approve', () => settle('crew'));
  shell.answer('crew.dismissAsk', () => settle('report'));
  shell.answer('crew.answerAsk', () => settle('report'));
  shell.answer('crew.landGoal', async () => {
    if (failing === null || failing === 'paused') await settle('merge');
    // That a merge has begun takes its notice away, whatever comes of it.
    else shell.give(shell.notices.filter(({ id }) => id !== 'merge'));
    return failing === null ? {} : { landing: { state: 'blocked', problem: failing } };
  });
  shell.answer('deskNotice.dismiss', (given) => {
    const { ids } = given as { ids: string[] };
    window.setTimeout(() => shell.give(shell.notices.filter(({ id }) => !ids.includes(id))), 50);
    return null;
  });
  followPointer(shell);
  if (!params.has('bare')) paintDesktop();
  return shell;
}

/** The shell knows where the pointer is without the page; a browser has to look. */
function followPointer(shell: FakeShell): void {
  let isInside = false;
  window.addEventListener('mousemove', ({ clientX, clientY }) => {
    const boxes: readonly Box[] = shell.boxes.at(-1) ?? [];
    const isOver = boxes.some(
      ({ x, y, width, height }) =>
        clientX >= x && clientX <= x + width && clientY >= y && clientY <= y + height,
    );
    if (isOver === isInside) return;
    isInside = isOver;
    shell.say({ kind: 'pointer', isInside });
  });
}
