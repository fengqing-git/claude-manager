import { Check, TriangleAlert, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Button, Dialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useInstances } from '@/ipc/queries';
import type { Team } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button as AppButton } from '@/ui/Button';
import { mayMove } from '../motion/motion';
import { teamName } from '../settings/projects/teamName';
import type { TeamFileSection } from '../teamsSearch';
import { ChecksPart } from './ChecksPart';
import { DispatchPart } from './DispatchPart';
import { FoldersPart } from './FoldersPart';
import { MemoryPart } from './MemoryPart';
import { flushEdits, type PendingEdits, PendingEditsProvider } from './pendingEdits';
import { RulesPart } from './RulesPart';
import { Section } from './Section';
import styles from './TeamFile.module.css';
import { TeamPart } from './TeamPart';

/** How long the page may still grow above the section as its parts load. */
const SETTLE_MS = 2000;

/**
 * Brings `section` to the top of the sheet's page and its heading under the focus. Parts above
 * it load after the sheet opens and push it down, so until the person scrolls or the page
 * settles, it is brought back to the top as they grow. Asked for another section while open,
 * the page glides there instead.
 */
function useSectionTarget(isOpen: boolean, section: TeamFileSection | undefined) {
  const body = useRef<HTMLDivElement>(null);
  const shown = useRef<{ isOpen: boolean; section: TeamFileSection | undefined }>({
    isOpen: false,
    section: undefined,
  });
  useEffect(() => {
    const was = shown.current;
    const isSwitch = was.isOpen && isOpen && was.section !== section;
    shown.current = { isOpen, section };
    if (!isOpen || !section) return;
    if (isSwitch) {
      const page = body.current;
      const target = page?.querySelector<HTMLElement>(`[data-file-section="${section}"]`);
      if (!page || !target) return;
      page.scrollTo({
        top: Math.max(0, target.offsetTop - 4),
        behavior: mayMove() ? 'smooth' : 'auto',
      });
      target.querySelector<HTMLElement>('h3')?.focus({ preventScroll: true });
      return;
    }
    let isTheirs = false;
    let observer: ResizeObserver | undefined;
    const align = () => {
      const page = body.current;
      const target = page?.querySelector<HTMLElement>(`[data-file-section="${section}"]`);
      if (!page || !target || isTheirs) return;
      page.scrollTop = Math.max(0, target.offsetTop - 4);
    };
    const leave = () => {
      isTheirs = true;
    };
    // After the dialog has taken the focus as it opens.
    const timer = window.setTimeout(() => {
      const page = body.current;
      if (!page) return;
      align();
      page
        .querySelector<HTMLElement>(`[data-file-section="${section}"] h3`)
        ?.focus({ preventScroll: true });
      page.addEventListener('wheel', leave, { passive: true });
      page.addEventListener('touchmove', leave, { passive: true });
      page.addEventListener('keydown', leave);
      if (typeof ResizeObserver !== 'undefined') {
        observer = new ResizeObserver(align);
        for (const part of page.children) observer.observe(part);
      }
    }, 0);
    const settle = window.setTimeout(() => observer?.disconnect(), SETTLE_MS);
    return () => {
      window.clearTimeout(timer);
      window.clearTimeout(settle);
      observer?.disconnect();
      const page = body.current;
      page?.removeEventListener('wheel', leave);
      page?.removeEventListener('touchmove', leave);
      page?.removeEventListener('keydown', leave);
    };
  }, [isOpen, section]);
  return body;
}

/**
 * 團隊檔案 (v3「泳道」): the team's ways of working as one page in a sheet over the scrim —
 * when tasks change hands, how work is checked and reported, the team memory, the project
 * folders, and the team itself. Each blue word is a choice; changes keep themselves and apply
 * from the next task.
 */
export function TeamFileSheet({
  team,
  section,
  isOpen,
  onOpenChange,
}: {
  team: Team;
  section?: TeamFileSection;
  isOpen: boolean;
  onOpenChange(open: boolean): void;
}) {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  const body = useSectionTarget(isOpen, section);
  const edits = useRef<PendingEdits>(new Map());
  const [isClosing, setClosing] = useState(false);
  const [isAsking, setAsking] = useState(false);
  // 「改動會自動存好」: closing keeps every edit still being typed first, and asks before
  // dropping one that cannot be kept as it stands.
  const requestClose = async () => {
    if (isClosing) return;
    setClosing(true);
    try {
      const result = await flushEdits(edits.current);
      if (result === 'saved') onOpenChange(false);
      else if (result === 'invalid') setAsking(true);
    } finally {
      setClosing(false);
    }
  };
  return (
    <>
      <ModalOverlay
        data-modal-overlay
        isOpen={isOpen}
        onOpenChange={(open) => {
          if (open) onOpenChange(true);
          else void requestClose();
        }}
        isDismissable
        className={styles.scrim}
      >
        <Modal className={styles.sheet}>
          <Dialog className={styles.dialog}>
            <PendingEditsProvider edits={edits.current}>
              <header className={styles.head}>
                <div className={styles.headText}>
                  <Heading slot="title" className={styles.title}>
                    {t('teamsSettings.file.title')}
                  </Heading>
                  <p className={styles.intro}>
                    {t('teamsSettings.file.intro', { team: teamName(team, instances, t) })}
                  </p>
                </div>
                <Button
                  className={styles.close}
                  aria-label={t('teamsSettings.file.close')}
                  onPress={() => void requestClose()}
                >
                  <X aria-hidden="true" />
                </Button>
              </header>
              <div ref={body} className={styles.body}>
                <Section id="rules" title={t('teamsSettings.file.sections.rules')}>
                  <RulesPart team={team} />
                </Section>
                <Section id="dispatch" title={t('teamsDispatch.policy.title')}>
                  <DispatchPart team={team} />
                </Section>
                <Section id="checks" title={t('teamsSettings.file.sections.checks')}>
                  <ChecksPart team={team} />
                </Section>
                <MemoryPart team={team} />
                <FoldersPart team={team} />
                <TeamPart team={team} />
              </div>
              <footer className={styles.foot}>
                <Check className={styles.saved} aria-hidden="true" />
                <span className={styles.footText}>{t('teamsSettings.file.saved')}</span>
                <Button
                  className={styles.done}
                  isDisabled={isClosing}
                  onPress={() => void requestClose()}
                >
                  {t('teamsSettings.file.done')}
                </Button>
              </footer>
            </PendingEditsProvider>
          </Dialog>
        </Modal>
      </ModalOverlay>
      <AlertDialog
        isOpen={isAsking}
        onOpenChange={setAsking}
        tone="danger"
        icon={<TriangleAlert />}
        title={t('teamsSettings.file.unsaved.title')}
        actions={(dismiss) => (
          <>
            <AppButton variant="primary" onPress={dismiss}>
              {t('teamsSettings.file.unsaved.back')}
            </AppButton>
            <AppButton
              variant="destructive"
              onPress={() => {
                dismiss();
                onOpenChange(false);
              }}
            >
              {t('teamsSettings.file.unsaved.discard')}
            </AppButton>
          </>
        )}
      >
        <p>{t('teamsSettings.file.unsaved.body')}</p>
      </AlertDialog>
    </>
  );
}
