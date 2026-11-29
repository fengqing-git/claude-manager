// A suggestion card's words (docs/team-dispatch.md〈建議卡〉): what nobody could take, what one
// press does, the button that does it, and the quiet line it becomes once decided.
import type { TFunction } from 'i18next';
import type { Team, TeamSuggestion, TeamSuggestionAction } from '@/ipc/types';
import { kindName, roleWord } from './words';

/** The role a card is about, by its id: the one it fills, adds back or gives the kind to. */
export function suggestionRole(action: TeamSuggestionAction): string | undefined {
  switch (action.type) {
    case 'addMember':
    case 'addKind':
      return action.role;
    case 'addRole':
      return action.preset;
    case 'openLineup':
      return action.role;
    case 'allowBorrowing':
      return undefined;
  }
}

/** The card's head: what nobody in the team could take. */
export function suggestionTitle(
  suggestion: Pick<TeamSuggestion, 'kind' | 'action'>,
  team: Pick<Team, 'roles'>,
  t: TFunction,
): string {
  if (suggestion.kind) {
    return t('teamsDispatch.card.title', { kind: kindName(suggestion.kind, t) });
  }
  const role = roleWord(team, suggestionRole(suggestion.action), t);
  return role ? t('teamsDispatch.card.titleRole', { role }) : t('teamsDispatch.card.titleAny');
}

/** What pressing the card's button does, as a sentence. */
export function suggestionBody(
  suggestion: Pick<TeamSuggestion, 'kind' | 'action'>,
  team: Pick<Team, 'roles'>,
  t: TFunction,
): string {
  const { action } = suggestion;
  const kind = suggestion.kind ? kindName(suggestion.kind, t) : null;
  switch (action.type) {
    case 'addMember':
      return t('teamsDispatch.card.addMember', {
        worker: action.worker.name,
        role: roleWord(team, action.role, t),
      });
    case 'addRole':
      return action.worker
        ? t('teamsDispatch.card.addRoleWith', {
            role: roleWord(team, action.preset, t),
            worker: action.worker.name,
          })
        : t('teamsDispatch.card.addRole', { role: roleWord(team, action.preset, t) });
    case 'addKind':
      return t('teamsDispatch.card.addKind', {
        role: roleWord(team, action.role, t),
        kind: kindName(action.kind, t),
      });
    case 'allowBorrowing':
      return t('teamsDispatch.card.allowBorrowing');
    case 'openLineup':
      if (kind) return t('teamsDispatch.card.openLineup', { kind });
      return action.role
        ? t('teamsDispatch.card.openLineupRole', { role: roleWord(team, action.role, t) })
        : t('teamsDispatch.card.openLineupAny');
  }
}

export function suggestionButton(action: TeamSuggestionAction, t: TFunction): string {
  return t(`teamsDispatch.card.button.${action.type}`);
}

/** The quiet line a decided card leaves in the conversation, without its time. */
export function decidedLine(
  suggestion: Pick<TeamSuggestion, 'kind' | 'action' | 'state'>,
  team: Pick<Team, 'roles'>,
  t: TFunction,
): string {
  const { action } = suggestion;
  if (suggestion.state === 'obsolete') return t('teamsDispatch.card.obsolete');
  const what = actionWords(suggestion, team, t);
  return suggestion.state === 'dismissed'
    ? t('teamsDispatch.card.dismissed', { what })
    : action.type === 'openLineup'
      ? t('teamsDispatch.card.appliedLineup')
      : t('teamsDispatch.card.applied', { what });
}

/** The action in a few words, for the lines that look back on it. */
export function actionWords(
  suggestion: Pick<TeamSuggestion, 'kind' | 'action'>,
  team: Pick<Team, 'roles'>,
  t: TFunction,
): string {
  const { action } = suggestion;
  switch (action.type) {
    case 'addMember':
      return t('teamsDispatch.card.what.addMember', {
        worker: action.worker.name,
        role: roleWord(team, action.role, t),
      });
    case 'addRole':
      return action.worker
        ? t('teamsDispatch.card.what.addRoleWith', {
            role: roleWord(team, action.preset, t),
            worker: action.worker.name,
          })
        : t('teamsDispatch.card.what.addRole', { role: roleWord(team, action.preset, t) });
    case 'addKind':
      return t('teamsDispatch.card.what.addKind', {
        role: roleWord(team, action.role, t),
        kind: kindName(action.kind, t),
      });
    case 'allowBorrowing':
      return t('teamsDispatch.card.what.allowBorrowing');
    case 'openLineup':
      return t('teamsDispatch.card.what.openLineup');
  }
}
