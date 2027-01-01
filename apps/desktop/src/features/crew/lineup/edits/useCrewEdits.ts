import { useQueryClient } from '@tanstack/react-query';
import { useMemo, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useDaemon } from '@/ipc/DaemonProvider';
import type {
  CrewMember,
  CrewProject,
  NewCrewMember,
  SetCrewMemberImage,
  UpdateCrewProject,
} from '@/ipc/types';
import { showToast, toastQueue } from '@/ui/Toast';
import { useRefusal } from '../../useRefusal';
import { type MemberPatch, withMember, withMoved } from './memberPatch';
import { editsOf, type Refuse } from './projectEdits';
import { startRemoval } from './removals';

export interface CrewEdits {
  /** Keeps a change to a card; `waits` holds typing and stepping back for a moment. */
  patch(member: string, patch: MemberPatch, options?: { waits?: boolean }): void;
  /** Sends what is still held back. */
  flush(): void;
  add(card: NewCrewMember): Promise<CrewMember | null>;
  move(member: string, before: string | undefined): void;
  hold(member: string, isHeld: boolean): void;
  /** Takes the card out, with a moment to take that back. */
  remove(member: CrewMember): void;
  setImage(params: Omit<SetCrewMemberImage, 'project'>): Promise<CrewProject | null>;
  update(
    patch: Omit<UpdateCrewProject, 'project' | 'toldOf'>,
    refuse?: Refuse,
  ): Promise<CrewProject | null>;
  /**
   * Gives the project one more folder, whatever it has by then. `isTold`: the person had before
   * them what an account's Antigravity starts there as they went to pick it, which makes this
   * their word that it may.
   */
  addFolder(folder: string, isTold: boolean, refuse?: Refuse): Promise<CrewProject | null>;
}

/** Changes to one project, shown at once and sent in turn. */
export function useCrewEdits(project: string): CrewEdits {
  const { t } = useTranslation();
  const daemon = useDaemon();
  const queryClient = useQueryClient();
  const refusal = useRefusal();
  const latest = useRef({ refusal, t });
  latest.current = { refusal, t };
  return useMemo(() => {
    const edits = editsOf(daemon, queryClient, project);
    const refuse: Refuse = (error) => latest.current.refusal(error);
    return {
      patch: (member, patch, { waits = false } = {}) => edits.patch(member, patch, refuse, waits),
      flush: () => edits.flushAll(),
      async add(card) {
        const name = card.name.trim().toLowerCase();
        const answer = await edits.send(
          'crew.addMember',
          (current) => ({ project: current.id, member: card }),
          refuse,
        );
        return answer?.members.find((each) => each.name.toLowerCase() === name) ?? null;
      },
      move(member, before) {
        void edits.sendShown(
          'crew.moveMember',
          (current) => withMoved(current, member, before),
          (current) => ({ project: current.id, member, ...(before ? { before } : {}) }),
          refuse,
        );
      },
      hold(member, isHeld) {
        void edits.sendShown(
          'crew.holdMember',
          (current) =>
            withMember(current, member, (card) => {
              const { isHeld: _, ...rest } = card;
              return isHeld ? { ...rest, isHeld } : rest;
            }),
          (current) => ({ project: current.id, member, isHeld }),
          refuse,
        );
      },
      remove(member) {
        const { t: words } = latest.current;
        let toast: string | null = null;
        const { undo } = startRemoval(edits, project, member.id, refuse, () => {
          if (toast !== null) toastQueue.close(toast);
        });
        toast = showToast({
          title: words('crewLineup.removed', { name: member.name }),
          action: { label: words('crewLineup.undo'), onAction: undo },
        });
      },
      setImage: (params) =>
        edits.send(
          'crew.setMemberImage',
          (current) => ({ project: current.id, ...params }),
          refuse,
        ),
      update: (patch, own) =>
        edits.sendShown(
          'crew.updateProject',
          ({ name, ...current }) => {
            const { name: wanted, ...rest } = patch;
            const kept = wanted === undefined ? name : wanted.trim() || undefined;
            return { ...current, ...rest, ...(kept ? { name: kept } : {}) };
          },
          (current) => ({ project: current.id, ...patch }),
          own ?? refuse,
        ),
      addFolder(folder, isTold, own) {
        const withIt = ({ folders }: CrewProject) =>
          folders.includes(folder) ? folders : [...folders, folder];
        return edits.sendShown(
          'crew.updateProject',
          (current) => ({ ...current, folders: withIt(current) }),
          (current) =>
            current.folders.includes(folder)
              ? null
              : {
                  project: current.id,
                  folders: withIt(current),
                  ...(isTold ? { toldOf: [folder] } : {}),
                },
          own ?? refuse,
        );
      },
    };
  }, [daemon, queryClient, project]);
}
