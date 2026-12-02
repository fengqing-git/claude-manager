// A project's changes, sent one at a time and each built from the project as it is when its turn
// comes, so quick edits never send back what the one before them replaced.
import type { QueryClient } from '@tanstack/react-query';
import type { DaemonClient } from '@/ipc/client';
import { upsertBy } from '@/ipc/events';
import type { MethodName, ParamsOf } from '@/ipc/methods';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewProject } from '@/ipc/types';
import { type MemberPatch, patched, toNewMember, withMember } from './memberPatch';
import { changeOverlay, dropOverlay, showOverlay } from './overlays';

/** The methods that answer with the whole project. */
export type ProjectMethod = Extract<
  MethodName,
  | 'crew.updateProject'
  | 'crew.addMember'
  | 'crew.updateMember'
  | 'crew.removeMember'
  | 'crew.moveMember'
  | 'crew.holdMember'
  | 'crew.setMemberImage'
>;

export type Refuse = (error: unknown) => void;

/** How long typing or stepping rests before it is sent. */
export const REST_MS = 400;

interface Draft {
  patch: MemberPatch;
  overlay: number;
  timer: number | null;
  refuse: Refuse;
}

export function writeProject(queryClient: QueryClient, project: CrewProject): void {
  queryClient.setQueryData<CrewProject[]>(queryKeys.crewProjects, (list) =>
    list ? upsertBy(list, project, (each) => each.id) : list,
  );
}

export class ProjectEdits {
  private chain: Promise<unknown> = Promise.resolve();
  private readonly drafts = new Map<string, Draft>();

  constructor(
    private readonly daemon: DaemonClient,
    private readonly queryClient: QueryClient,
    private readonly project: string,
  ) {}

  private current(): CrewProject | undefined {
    return this.queryClient
      .getQueryData<CrewProject[]>(queryKeys.crewProjects)
      ?.find((each) => each.id === this.project);
  }

  /** In turn; resolves to the project as answered, or null when refused or nothing to send. */
  send<M extends ProjectMethod>(
    method: M,
    build: (project: CrewProject) => ParamsOf<M> | null,
    refuse: Refuse,
  ): Promise<CrewProject | null> {
    const run = this.chain.then(async () => {
      const project = this.current();
      const params = project ? build(project) : null;
      if (!params) return null;
      try {
        const answer = (await this.daemon.call(method, params)) as CrewProject;
        writeProject(this.queryClient, answer);
        return answer;
      } catch (error) {
        refuse(error);
        return null;
      }
    });
    this.chain = run;
    return run;
  }

  /** Shown at once, and kept shown until its answer is in the list. */
  async sendShown<M extends ProjectMethod>(
    method: M,
    apply: (project: CrewProject) => CrewProject,
    build: (project: CrewProject) => ParamsOf<M> | null,
    refuse: Refuse,
  ): Promise<CrewProject | null> {
    const overlay = showOverlay(this.project, apply);
    const answer = await this.send(method, build, refuse);
    settle(overlay);
    return answer;
  }

  /** Merges into what is still unsent of this card. */
  patch(member: string, patch: MemberPatch, refuse: Refuse, waits: boolean): void {
    const before = this.drafts.get(member);
    const draft: Draft = before ?? { patch: {}, overlay: 0, timer: null, refuse };
    draft.patch = { ...draft.patch, ...patch };
    draft.refuse = refuse;
    const whole = draft.patch;
    const apply = (project: CrewProject) =>
      withMember(project, member, (card) => patched(card, whole));
    if (before) changeOverlay(draft.overlay, apply);
    else draft.overlay = showOverlay(this.project, apply);
    this.drafts.set(member, draft);
    if (draft.timer !== null) window.clearTimeout(draft.timer);
    draft.timer = waits ? window.setTimeout(() => this.flush(member), REST_MS) : null;
    if (!waits) this.flush(member);
  }

  /** Sends what this card still holds back. */
  flush(member: string): void {
    const draft = this.drafts.get(member);
    if (!draft) return;
    this.drafts.delete(member);
    if (draft.timer !== null) window.clearTimeout(draft.timer);
    void this.send(
      'crew.updateMember',
      (project) => {
        const card = project.members.find((each) => each.id === member);
        if (!card) return null;
        const next = toNewMember(patched(card, draft.patch));
        // Typed and taken back: nothing to send.
        if (JSON.stringify(next) === JSON.stringify(toNewMember(card))) return null;
        return { project: project.id, id: member, member: next };
      },
      draft.refuse,
    ).then(() => settle(draft.overlay));
  }

  /** Unsent words of this card are let go. */
  drop(member: string): void {
    const draft = this.drafts.get(member);
    if (!draft) return;
    this.drafts.delete(member);
    if (draft.timer !== null) window.clearTimeout(draft.timer);
    dropOverlay(draft.overlay);
  }

  flushAll(): void {
    for (const member of [...this.drafts.keys()]) this.flush(member);
  }
}

/** After the list has told its readers (it does so on its next turn), so nothing flickers back. */
export function settle(overlay: number): void {
  window.setTimeout(() => dropOverlay(overlay), 0);
}

const kept = new WeakMap<QueryClient, Map<string, ProjectEdits>>();

export function editsOf(
  daemon: DaemonClient,
  queryClient: QueryClient,
  project: string,
): ProjectEdits {
  let mine = kept.get(queryClient);
  if (!mine) {
    mine = new Map();
    kept.set(queryClient, mine);
  }
  let edits = mine.get(project);
  if (!edits) {
    edits = new ProjectEdits(daemon, queryClient, project);
    mine.set(project, edits);
  }
  return edits;
}
