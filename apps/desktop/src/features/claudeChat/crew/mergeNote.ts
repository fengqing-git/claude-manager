// What comes with a merge that went in: what stayed behind, or that the task goes on. The daemon
// says it in its own words (`crew/git`, `crew/actions/close.rs`), which 監工 reads too; those known
// here read in the person's language, any other as it came.
import type { TFunction } from 'i18next';

const SECRETS =
  /^new files that look like secrets were not committed \((.+?)(?: and (\d+) more)?\); they are in its worktree/;
const COMMITTED = /^it had changes that were not committed: they are committed on (\S+), which/;
const UNMERGED = /^(\S+) has commits that were not merged; it stays/;
const GOES_ON = 'a message came for it meanwhile: it goes on with that';

export function mergeNote(reason: string, t: TFunction): string {
  const secrets = SECRETS.exec(reason);
  if (secrets) {
    return t('crew.merge.note.secrets', {
      files: (secrets[1] ?? '').split(', ').join(t('chat.tools.join')),
      more: Number(secrets[2] ?? 0),
    });
  }
  const committed = COMMITTED.exec(reason);
  if (committed) return t('crew.merge.note.committed', { branch: committed[1] });
  const unmerged = UNMERGED.exec(reason);
  if (unmerged) return t('crew.merge.note.unmerged', { branch: unmerged[1] });
  return reason === GOES_ON ? t('crew.merge.note.goesOn') : reason;
}
