import { useEffect, useLayoutEffect } from 'react';
import { I18nextProvider } from 'react-i18next';
import { isLanguage, languageFromLocale, languageTag } from '@/i18n/language';
import { LiveRegion } from '@/ui/LiveRegion';
import type { DeskState } from './model/desk';
import type { NoticeLook, NoticeShell } from './shell/shell';
import { NoticeStack } from './stack/NoticeStack';
import { PileBoundary } from './stack/PileBoundary';
import { useDesk } from './useDesk';
import { words } from './words/words';

export function applyLook({ language, theme }: NoticeLook): void {
  const known = isLanguage(language) ? language : languageFromLocale(language);
  const page = document.documentElement;
  if (words.language !== known) void words.changeLanguage(known);
  page.lang = languageTag(known);
  if (theme === null) delete page.dataset.theme;
  else page.dataset.theme = theme;
}

/** What the stylesheets ask of the window: only the shell knows, not the page. */
function useRootMarks({ isShown, isInside, hasKeyboard }: DeskState): void {
  useLayoutEffect(() => {
    const page = document.documentElement;
    page.toggleAttribute('data-shown', isShown);
    page.toggleAttribute('data-inside', isInside);
    page.toggleAttribute('data-keyboard', hasKeyboard);
  }, [isShown, isInside, hasKeyboard]);
}

interface NoticeAppProps {
  shell: NoticeShell;
  look: NoticeLook;
}

/** What goes wrong in keeping the cards, not only in drawing them, leaves the corner free too. */
export function NoticeApp(props: NoticeAppProps) {
  return (
    <PileBoundary shell={props.shell} of={props.shell}>
      <Notices {...props} />
    </PileBoundary>
  );
}

function Notices({ shell, look }: NoticeAppProps) {
  const desk = useDesk(shell, look);
  const { state } = desk;
  useEffect(() => applyLook(state.look), [state.look]);
  useRootMarks(state);
  return (
    <I18nextProvider i18n={words}>
      <PileBoundary shell={shell} of={state.list}>
        <NoticeStack desk={desk} shell={shell} />
      </PileBoundary>
      <LiveRegion />
    </I18nextProvider>
  );
}
