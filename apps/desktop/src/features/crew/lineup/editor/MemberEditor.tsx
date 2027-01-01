import { type RefObject, useCallback, useEffect, useRef, useState } from 'react';
import { Dialog, Popover } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewMember, CrewProject } from '@/ipc/types';
import type { CrewEdits } from '../edits/useCrewEdits';
import { useGapToCard } from './gapToCard';
import { LookPanel } from './LookPanel';
import { MainPanel } from './MainPanel';
import styles from './MemberEditor.module.css';
import { ModelPanel } from './ModelPanel';
import { SpecPanel } from './SpecPanel';
import { WhoPanel } from './WhoPanel';

export type EditorPanel = 'main' | 'who' | 'model' | 'look' | 'spec';

/**
 * A card's settings beside it: its name and look, who does it, how, and what 駕駛員 should know.
 * Everything keeps itself as it is changed; who does it, a model by its id and its look are
 * panels of the same popover, a step in and back.
 */
export function MemberEditor({
  project,
  member,
  firstPanel,
  selectsName = false,
  triggerRef,
  edits,
  onRemove,
  onClose,
}: {
  project: CrewProject;
  member: CrewMember;
  firstPanel: EditorPanel;
  /** A card just made without a name of its own: its name is ready to be typed over. */
  selectsName?: boolean;
  triggerRef: RefObject<HTMLElement | null>;
  edits: CrewEdits;
  onRemove: () => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const [panel, setPanel] = useState<EditorPanel>(firstPanel);
  /** The panel just left for the first one: a step back goes the other way than a step in. */
  const [cameFrom, setCameFrom] = useState<EditorPanel | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const gap = useGapToCard(triggerRef);
  const show = (next: EditorPanel) => {
    setCameFrom(next === 'main' ? panel : null);
    setPanel(next);
  };
  // The keyboard goes back to the row that led there, once the press that chose is through:
  // a mouse takes the focus along with it.
  useEffect(() => {
    if (cameFrom === null) return;
    const frame = requestAnimationFrame(() => {
      const row = `[data-opens="${cameFrom}"]`;
      box.current?.querySelector<HTMLElement>(`button${row}, ${row} button`)?.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, [cameFrom]);
  // React Aria places a popover again on its own resize, which the most it may be high hides:
  // when the content grows it is told to, so it moves to make room before it scrolls.
  const measure = useCallback((element: HTMLDivElement | null) => {
    if (!element || typeof ResizeObserver === 'undefined') return;
    let height = element.offsetHeight;
    const observer = new ResizeObserver(() => {
      if (element.offsetHeight === height) return;
      height = element.offsetHeight;
      window.dispatchEvent(new Event('resize'));
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  // What was still being typed is kept when the popover goes, whichever way it goes.
  useEffect(() => () => edits.flush(), [edits]);
  return (
    <Popover
      isOpen
      onOpenChange={(isOpen) => {
        if (!isOpen) onClose();
      }}
      triggerRef={triggerRef}
      placement="right top"
      offset={gap}
      crossOffset={-6}
      containerPadding={12}
      className={styles.popover}
      data-crew-glass=""
    >
      <Dialog
        className={styles.dialog}
        aria-label={t('crewLineup.editor.label', { name: member.name })}
      >
        <div ref={measure}>
          <div
            key={panel}
            ref={box}
            className={styles.panel}
            data-back={cameFrom !== null || undefined}
          >
            {panel === 'main' ? (
              <MainPanel
                project={project}
                member={member}
                edits={edits}
                selectsName={selectsName && cameFrom === null}
                onShow={show}
                onRemove={onRemove}
                onClose={onClose}
              />
            ) : panel === 'who' ? (
              <WhoPanel member={member} edits={edits} onBack={() => show('main')} />
            ) : panel === 'model' ? (
              <ModelPanel member={member} edits={edits} onBack={() => show('main')} />
            ) : panel === 'spec' ? (
              <SpecPanel
                project={project.id}
                member={member}
                edits={edits}
                onBack={() => show('main')}
              />
            ) : (
              <LookPanel
                project={project.id}
                member={member}
                edits={edits}
                onBack={() => show('main')}
              />
            )}
          </div>
        </div>
      </Dialog>
    </Popover>
  );
}
