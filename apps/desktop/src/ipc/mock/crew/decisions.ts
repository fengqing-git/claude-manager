// What the person decided of 駕駛員's questions and reports' lines (`crew.decisions`): those of
// `decisionSamples.ts`, and each the preview answers or dismisses.
import type { CrewAsk, CrewDecision, CrewDecisionPage, CrewDecisionsQuery } from '../../types';
import { type CrewState, missing, refused } from './state';

const PAGE = 50;
const MAX_PAGE = 100;

/** Keeps what the person did with an ask of the goal. */
export function recordDecision(
  crew: CrewState,
  goal: string,
  ask: CrewAsk,
  answer: string | undefined,
): void {
  crew.decisions.unshift({
    id: ask.id,
    goal,
    title: '',
    ...(ask.task ? { task: ask.task } : {}),
    kind: ask.kind,
    text: ask.text,
    ...(ask.options ? { options: [...ask.options] } : {}),
    ...(ask.recommended ? { recommended: ask.recommended } : {}),
    ...(ask.urgency ? { urgency: ask.urgency } : {}),
    ...(ask.due ? { due: ask.due } : {}),
    ...(answer === undefined ? {} : { answer }),
    by: 'you',
    askedAt: ask.at,
    at: crew.runtime.timestamp(),
  });
}

function hasWords(decision: CrewDecision, words: string): boolean {
  const texts = [decision.text, decision.title, decision.answer ?? '', ...(decision.options ?? [])];
  return texts.some((text) => text.toLowerCase().includes(words));
}

export function decisionsOf(crew: CrewState, query: CrewDecisionsQuery): CrewDecisionPage {
  crew.project(query.project);
  if (query.goal && crew.goals.every((goal) => goal.id !== query.goal)) throw missing('goal');
  const start = query.after ? Number(query.after) : 0;
  if (!Number.isInteger(start) || start < 0) {
    throw refused('invalid_request', 'after is the next of the page before', {
      reason: 'invalid',
    });
  }
  const words = query.text?.trim().toLowerCase() ?? '';
  const limit = Math.min(Math.max(query.limit ?? PAGE, 1), MAX_PAGE);
  const titles = new Map(crew.goals.map((goal) => [goal.id, goal]));
  const found = crew.decisions
    .map((decision) => ({ ...decision, title: titles.get(decision.goal)?.title ?? '' }))
    .filter((decision) => titles.get(decision.goal)?.project === query.project)
    .filter((decision) => !query.goal || decision.goal === query.goal)
    .filter((decision) => !words || hasWords(decision, words))
    .toSorted((a, b) => b.at.localeCompare(a.at));
  const page = found.slice(start, start + limit);
  const next = start + limit < found.length ? String(start + limit) : undefined;
  return { decisions: structuredClone(page), ...(next ? { next } : {}) };
}
