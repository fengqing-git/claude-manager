// What an account's sign-ins mean for 協作 in the preview: how it stands as a worker by either
// engine, and, once its own engine needs an authorization, a task and a goal that wait for it.
import { resolveEngine } from '@/features/engines/engineModel';
import type {
  ClaudeEngineState,
  ClaudeEngines,
  CrewTask,
  CrewWorker,
  CrewWorkerSignIn,
} from '../../types';
import { crewIds, goalIds, workerKey } from './samples';
import type { CrewState } from './state';

const WAITING_TASK = 'tengin';

function standing({ state }: ClaudeEngineState): CrewWorkerSignIn {
  switch (state) {
    case 'ready':
      return { state: 'ready' };
    case 'needs_authorization':
      return { state: 'unavailable', problem: 'needs_authorization' };
    case 'ended':
    case 'signed_out':
      return { state: 'unavailable', problem: 'signed_out' };
  }
}

function setWorker(worker: CrewWorker, engines: ClaudeEngines): void {
  const { problem: _problem, detail: _detail, until: _until, ...cli } = standing(engines.cli);
  delete worker.problem;
  delete worker.detail;
  delete worker.until;
  Object.assign(worker, cli, _problem ? { problem: _problem } : {});
  if (engines.isOneSignIn || engines.desktop.state === 'signed_out') delete worker.desktop;
  else worker.desktop = standing(engines.desktop);
}

function waitingTask(state: CrewState, account: string): CrewTask | null {
  const like = state.tasks.find((task) => task.state === 'waiting');
  const card = state.projects
    .find((project) => project.id === crewIds.app)
    ?.members.find((member) => !member.isLead && workerKey(member.worker) === `account:${account}`);
  if (!like || !card) return null;
  const {
    dependsOn: _dependsOn,
    uses: _uses,
    model: _model,
    effort: _effort,
    tier: _tier,
    ...base
  } = structuredClone(like);
  return {
    ...base,
    ...(card.model ? { model: card.model } : {}),
    ...(card.effort ? { effort: card.effort } : {}),
    id: WAITING_TASK,
    title: '登入頁無障礙檢查',
    member: card.id,
    memberName: card.name,
    worker: card.worker,
    workerName: card.workerName,
    next: 'you',
    wait: { reason: 'resting' },
    since: state.runtime.timestamp(),
  };
}

export function noteEngines(state: CrewState, account: string, engines: ClaudeEngines): void {
  const worker = state.workers.find((each) => workerKey(each.worker) === `account:${account}`);
  if (!worker) return;
  setWorker(worker, engines);
  state.countWorkers();
  state.runtime.emit({ event: 'crew.workers', data: structuredClone(state.workers) });

  const setting = state.runtime.findInstance(account).instance.engine;
  const needs = engines[resolveEngine(engines, undefined, setting)].state === 'needs_authorization';
  const known = state.tasks.find((task) => task.id === WAITING_TASK);
  const goal = state.goals.find((each) => each.id === goalIds.release);
  if (needs) {
    const task = known ?? waitingTask(state, account);
    if (task && !known) {
      state.tasks.push(task);
      state.changed(task);
    }
    if (goal && goal.state === 'idle') {
      goal.state = 'waiting';
      goal.waiting = {
        reason: 'needs_authorization',
        worker: { worker: worker.worker, name: worker.name },
      };
      state.changedGoal(goal);
    }
    return;
  }
  if (known && known.state === 'waiting') state.goOn(known);
  if (goal?.waiting?.reason === 'needs_authorization') {
    goal.state = 'idle';
    delete goal.waiting;
    state.changedGoal(goal);
  }
}
