// The goals of the role-based teams as the daemon's lead runner keeps them (`lead/`,
// docs/role-teams.md〈怎麼開始〉〈換人〉): which 監工 account runs each main conversation, when one
// waits for a lead and why, and what archiving a goal or the server pausing the chat engine does.
import type { Methods } from '../../methods';
import type {
  InstanceId,
  Team,
  TeamActivity,
  TeamGoal,
  TeamGoalWaiting,
  TeamHandoverCause,
  TeamMemberName,
  TeamMemberRef,
} from '../../types';
import type { MockRuntime } from '../runtime';
import { leadChatsOf } from './leadChats';
import { MENU_TOLD_MS } from './leadDesktop';

/** What the goals need of the teams' mock. */
export interface GoalsHost {
  runtime: MockRuntime;
  /** The team, or `not_found`. */
  team(id: string): Team;
  findTeam(id: string): Team | undefined;
  /** Paused by the person (暫停這位成員), by worker key. */
  isHeld(key: string): boolean;
  /** Its Claude Code sign-in ended, by worker key. */
  isSignedOut(key: string): boolean;
  addActivity(team: string, entry: Omit<TeamActivity, 'seq'>): void;
  /** Who runs a goal changed: the team's member counts follow. */
  leadsChanged(team: string): void;
}

interface LeadMember {
  worker: { account: InstanceId };
  name: string;
}

type Choice = { member: LeadMember } | { waiting: TeamGoalWaiting };

/** How long a new goal takes to start on its lead. */
const START_MS = 1200;

/** At most this many lead changes are kept on a goal (`MAX_LEAD_CHANGES`). */
const MAX_LEAD_CHANGES = 20;
const MAX_TITLE_CHARS = 120;
const LETTERS = 'abcdefghijklmnopqrstuvwxyz0123456789';

function keyOf(worker: TeamMemberRef): string {
  return 'account' in worker ? `account:${worker.account}` : `agent:${worker.agent}`;
}

function newId(taken: (id: string) => boolean): string {
  for (;;) {
    let id = 'o';
    for (let index = 0; index < 5; index += 1) {
      id += LETTERS[Math.floor(Math.random() * LETTERS.length)];
    }
    if (!taken(id)) return id;
  }
}

/** The 監工 role's accounts, in the role's order: only accounts take a conversation over. */
export function leadMembers(team: Team | undefined): LeadMember[] {
  const members = team?.roles.find((role) => role.id === 'lead')?.members ?? [];
  return members.flatMap((member) =>
    'account' in member.worker ? [{ worker: member.worker, name: member.name }] : [],
  );
}

/** `from` first, then the rest in order; or the ones after `after`, which comes last. */
function inOrder(
  members: LeadMember[],
  order: { from?: TeamMemberRef; after?: TeamMemberRef },
): LeadMember[] {
  const at = (worker: TeamMemberRef | undefined) =>
    worker ? members.findIndex((member) => keyOf(member.worker) === keyOf(worker)) : -1;
  const after = at(order.after);
  if (after >= 0) return [...members.slice(after + 1), ...members.slice(0, after + 1)];
  const from = at(order.from);
  if (from >= 0) {
    return [members[from] as LeadMember, ...members.slice(0, from), ...members.slice(from + 1)];
  }
  return members;
}

/** The goal as the daemon tells it: no key left at `undefined`. */
function trimmed(goal: TeamGoal): TeamGoal {
  const entries = Object.entries(goal).filter(([, value]) => value !== undefined);
  return Object.fromEntries(entries) as TeamGoal;
}

export class MockGoals {
  private goals: TeamGoal[];
  /** The first message of a goal no lead took up yet. */
  private readonly firsts = new Map<string, string>();
  /** The server's words while it pauses the daemon's chat engine. */
  private engineWords: string | null = null;
  /** What the goals the paused engine stopped were doing. */
  private readonly stopped = new Map<string, TeamGoal['state']>();

  constructor(
    private readonly host: GoalsHost,
    goals: TeamGoal[],
  ) {
    this.goals = goals;
    // A menu that holds a lead's terminal is told with the goal, as the daemon tells it.
    leadChatsOf(host.runtime).onMenuChange((session) => {
      const goal = this.goals.find((one) => one.chat?.session === session);
      if (goal) this.host.runtime.emit({ event: 'teams.goal', data: this.shown(goal) });
    });
  }

  /** The goal as the daemon tells it: where its lead's terminal is, and a menu holding it. */
  private shown(goal: TeamGoal): TeamGoal {
    const chats = leadChatsOf(this.host.runtime);
    const session = goal.chat?.session;
    const isRun = session !== undefined && (goal.state === 'starting' || goal.state === 'running');
    const since = isRun && goal.state === 'running' ? chats.menuSinceOf(session) : undefined;
    const isTold =
      since !== undefined && this.host.runtime.now() - Date.parse(since) >= MENU_TOLD_MS;
    return structuredClone(
      trimmed({
        ...goal,
        host: isRun ? chats.hostOf(session) : undefined,
        menuSince: isTold ? since : undefined,
      }),
    );
  }

  /** A goal the samples bring in later (phase 2's), as if it had always been there. */
  add(goal: TeamGoal): void {
    if (!this.goals.some((one) => one.id === goal.id)) this.goals = [...this.goals, goal];
  }

  all(): readonly TeamGoal[] {
    return this.goals;
  }

  ofTeam(team: string): TeamGoal[] {
    return this.goals
      .filter((goal) => goal.team === team)
      .sort((first, second) => second.createdAt.localeCompare(first.createdAt))
      .map((goal) => this.shown(goal));
  }

  /** Who led goal `id` at `at`: the one a later change moved it from, else its lead now. */
  leadAt(id: string | undefined, at: string): TeamMemberName | undefined {
    const goal = this.goals.find((one) => one.id === id);
    if (!goal) return undefined;
    const later = (goal.leadChanges ?? []).find((change) => change.at > at);
    return later ? later.from : goal.lead;
  }

  /** A main conversation runs on a lead now. */
  isRunning(goal: TeamGoal): boolean {
    return (
      !goal.isArchived && goal.lead !== undefined && ['starting', 'running'].includes(goal.state)
    );
  }

  start({ team, text, folder }: Methods['teams.startGoal']['params']): TeamGoal {
    const found = this.host.team(team);
    const runtime = this.host.runtime;
    if (text.trim() === '') {
      runtime.fail('invalid_request', 'say what the goal is', { text: 'empty' });
    }
    if (folder !== undefined && !found.folders.includes(folder)) {
      runtime.fail('invalid_request', "the folder is not one of the team's", {
        reason: 'not_a_team_folder',
      });
    }
    if (folder === undefined && found.folders.length === 0) {
      runtime.fail('invalid_request', 'the team has no folder to work in yet', {
        reason: 'no_folder',
      });
    }
    const title =
      text
        .split('\n')
        .map((line) => line.trim())
        .find((line) => line !== '')
        ?.slice(0, MAX_TITLE_CHARS) ?? '';
    const now = runtime.timestamp();
    const goal: TeamGoal = {
      id: newId((id) => this.goals.some((other) => other.id === id)),
      team,
      title: title || 'Goal',
      folder: folder ?? found.folders[0],
      state: 'starting',
      createdAt: now,
      updatedAt: now,
    };
    this.goals = [goal, ...this.goals];
    this.firsts.set(goal.id, text);
    return this.takeUp(goal.id);
  }

  /** Opening a goal takes it up again; an archived one stays as it is. */
  open(id: string): TeamGoal {
    const found = this.find(id);
    if (found.isArchived || !this.host.findTeam(found.team)) return structuredClone(found);
    if (found.state !== 'idle' && found.state !== 'waiting_lead') return structuredClone(found);
    if (found.state === 'waiting_lead' && found.waiting?.cause === 'engine_paused') {
      return structuredClone(found);
    }
    return this.takeUp(id);
  }

  /** Archiving ends the goal's conversation; its lead stays, for when it opens again. */
  update({ goal, title, isArchived }: Methods['teams.updateGoal']['params']): TeamGoal {
    const found = this.find(goal);
    const ends = isArchived === true && found.state !== 'idle';
    return this.set(goal, {
      ...(title === undefined ? {} : { title: title.trim() }),
      ...(isArchived === undefined ? {} : { isArchived }),
      ...(ends ? { state: 'idle' as const, chat: undefined, waiting: undefined } : {}),
    });
  }

  /** The team is being deleted: its main conversations end. */
  endTeam(team: string): void {
    for (const goal of this.goals.filter((one) => one.team === team && one.state !== 'idle')) {
      this.set(goal.id, { state: 'idle', chat: undefined, waiting: undefined });
    }
  }

  /** The team is gone, and its goals with it. */
  forgetTeam(team: string): void {
    for (const goal of this.goals.filter((one) => one.team === team)) {
      this.firsts.delete(goal.id);
      this.stopped.delete(goal.id);
    }
    this.goals = this.goals.filter((goal) => goal.team !== team);
  }

  /** The goal's lead reached a limit: the next 監工 member takes the same conversation up. */
  handOver(id: string, cause: TeamHandoverCause): TeamGoal {
    const found = this.find(id);
    if (!found.lead || !found.session) return structuredClone(found);
    const choice = this.pick(found, found.lead.worker);
    if (!('member' in choice) || keyOf(choice.member.worker) === keyOf(found.lead.worker)) {
      return structuredClone(found);
    }
    return this.run(id, choice.member, cause);
  }

  /**
   * The server pauses the daemon's chat engine, or lets it run again: goals wait without a lead
   * meanwhile, and then go on where they were, on the lead they had.
   */
  pauseEngine(isPaused: boolean, words: string): void {
    if (isPaused) {
      this.engineWords = words;
      for (const goal of this.goals) {
        if (goal.isArchived || !['running', 'starting', 'idle'].includes(goal.state)) continue;
        this.stopped.set(goal.id, goal.state);
        this.waitForLead(goal.id, this.engineWaiting());
      }
      return;
    }
    this.engineWords = null;
    for (const goal of this.goals) {
      if (goal.state !== 'waiting_lead' || goal.waiting?.cause !== 'engine_paused') continue;
      if (this.stopped.get(goal.id) === 'idle') {
        this.set(goal.id, { state: 'idle', waiting: undefined });
      } else {
        this.takeUp(goal.id);
      }
    }
    this.stopped.clear();
  }

  /** The goal's folder could not be given to its lead: it waits, saying why. */
  refuseFolder(id: string, why: string): TeamGoal {
    const found = this.find(id);
    const lead = found.lead ?? leadMembers(this.host.findTeam(found.team))[0];
    return this.waitForLead(id, {
      ...(lead ? { worker: lead } : {}),
      reason: `the goal's folder could not be shared: ${why}`,
      cause: 'folder_not_shared',
    });
  }

  /** The lead's Claude Code did not get ready in time: the goal waits until it is opened again. */
  notReady(id: string): TeamGoal {
    const found = this.find(id);
    const lead = found.lead ?? leadMembers(this.host.findTeam(found.team))[0];
    return this.waitForLead(id, {
      ...(lead ? { worker: lead } : {}),
      reason: "the lead's Claude Code did not get ready in time",
      cause: 'claude_not_ready',
    });
  }

  /**
   * Members were paused, let go on, signed out or in: a goal whose lead may not run it moves to
   * the next 監工 member, or waits; one waiting for its members is taken up when one can.
   */
  recheck(): void {
    for (const goal of this.goals) {
      if (goal.isArchived) continue;
      if (this.isRunning(goal) && goal.lead) {
        const key = keyOf(goal.lead.worker);
        const cause = this.host.isHeld(key)
          ? 'member_held'
          : this.host.isSignedOut(key)
            ? 'sign_in_ended'
            : null;
        if (!cause) continue;
        const choice = this.pick(goal, goal.lead.worker);
        if ('member' in choice) this.run(goal.id, choice.member, cause);
        else this.waitForLead(goal.id, choice.waiting);
      } else if (goal.state === 'waiting_lead' && !goal.waiting?.cause && !this.engineWords) {
        this.takeUp(goal.id);
      }
    }
  }

  find(id: string): TeamGoal {
    const found = this.goals.find((goal) => goal.id === id);
    return (
      found ??
      this.host.runtime.fail('not_found', `goal ${id} was not found`, {
        what: 'goal',
        reference: id,
      })
    );
  }

  /** Whoever may run the goal now takes it up, the lead that ran it last first (`lead/start.rs`). */
  private takeUp(id: string): TeamGoal {
    if (this.engineWords !== null) return this.waitForLead(id, this.engineWaiting());
    const choice = this.pick(this.find(id));
    return 'member' in choice ? this.run(id, choice.member) : this.waitForLead(id, choice.waiting);
  }

  /**
   * Who of the 監工 role's accounts can take the goal, in order (`lead/pick.rs`): one paused or
   * signed out cannot; when nobody can, the goal waits for the first of them.
   */
  private pick(goal: TeamGoal, after?: TeamMemberRef): Choice {
    const members = leadMembers(this.host.findTeam(goal.team));
    if (members.length === 0) {
      return { waiting: { reason: 'the team has no account in its lead role' } };
    }
    const ordered = inOrder(members, after ? { after } : { from: goal.lead?.worker });
    let first: { member: LeadMember; why: string } | null = null;
    for (const member of ordered) {
      const key = keyOf(member.worker);
      const why = this.host.isHeld(key)
        ? 'is paused'
        : this.host.isSignedOut(key)
          ? 'is signed out of Claude Code'
          : null;
      if (!why) return { member };
      first ??= { member, why };
    }
    const blocked = first as { member: LeadMember; why: string };
    return {
      waiting: {
        worker: blocked.member,
        reason: `no lead member can take it now; ${blocked.member.name} ${blocked.why}`,
      },
    };
  }

  /** The goal runs on `member`, in the same session; a change of lead is told in its chat. */
  private run(id: string, member: LeadMember, cause?: TeamHandoverCause): TeamGoal {
    const found = this.find(id);
    const runtime = this.host.runtime;
    const first = this.firsts.get(id);
    const session = found.session ?? crypto.randomUUID();
    if (first !== undefined) {
      this.firsts.delete(id);
      leadChatsOf(runtime).start(session, first);
    }
    const to: TeamMemberName = { worker: member.worker, name: member.name };
    const from = found.lead;
    const isChange = from !== undefined && keyOf(from.worker) !== keyOf(member.worker);
    const now = runtime.timestamp();
    const changed = this.set(id, {
      session,
      lead: to,
      chat: { instance: member.worker.account, session },
      state: first === undefined ? 'running' : 'starting',
      waiting: undefined,
      ...(isChange
        ? {
            leadChanges: [
              ...(found.leadChanges ?? []),
              { from, to, ...(cause ? { cause } : {}), at: now },
            ].slice(-MAX_LEAD_CHANGES),
          }
        : {}),
    });
    if (isChange) {
      this.host.addActivity(found.team, {
        at: now,
        goal: id,
        worker: to,
        what: { kind: 'leadChanged', from, ...(cause ? { cause } : {}) },
      });
    }
    if (first !== undefined) {
      runtime.schedule(START_MS, () => {
        if (this.goals.find((goal) => goal.id === id)?.state === 'starting') {
          this.set(id, { state: 'running' });
        }
      });
    }
    return changed;
  }

  /** The goal waits for a lead, as `waiting` says; told only when that changed. */
  private waitForLead(id: string, waiting: TeamGoalWaiting): TeamGoal {
    const found = this.find(id);
    if (
      found.state === 'waiting_lead' &&
      JSON.stringify(found.waiting) === JSON.stringify(waiting)
    ) {
      return structuredClone(found);
    }
    return this.set(id, { state: 'waiting_lead', waiting, chat: undefined });
  }

  private engineWaiting(): TeamGoalWaiting {
    return {
      reason: `the server paused the daemon's chat engine for now: ${this.engineWords ?? ''}`,
      cause: 'engine_paused',
    };
  }

  private set(id: string, patch: Partial<TeamGoal>): TeamGoal {
    const before = this.find(id);
    const next = trimmed({ ...before, ...patch, updatedAt: this.host.runtime.timestamp() });
    this.goals = this.goals.map((goal) => (goal.id === id ? next : goal));
    this.host.runtime.emit({ event: 'teams.goal', data: this.shown(next) });
    if (this.isRunning(before) !== this.isRunning(next) || before.lead !== next.lead) {
      this.host.leadsChanged(next.team);
    }
    return structuredClone(next);
  }
}
