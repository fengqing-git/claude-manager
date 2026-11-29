import { classNames } from '@/ui/classNames';
import styles from './ReleaseNotes.module.css';

type Block = { kind: 'paragraph'; text: string } | { kind: 'list'; items: string[] };

const BULLET = /^\s*(?:[-*•·]|\d{1,2}[.)])\s+/;

/** Plain text as written: paragraphs, and lines starting with 「- 」 as a list. Never HTML. */
export function parseNotes(notes: string): Block[] {
  const blocks: Block[] = [];
  for (const raw of notes.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line) continue;
    const last = blocks.at(-1);
    if (BULLET.test(line)) {
      const item = line.replace(BULLET, '');
      if (last?.kind === 'list') last.items.push(item);
      else blocks.push({ kind: 'list', items: [item] });
    } else {
      blocks.push({ kind: 'paragraph', text: line });
    }
  }
  return blocks;
}

/** What a release changed, in the words of whoever published it. */
export function ReleaseNotes({ notes, className }: { notes: string; className?: string }) {
  const blocks = parseNotes(notes);
  if (blocks.length === 0) return null;
  return (
    <div className={classNames(styles.notes, 'selectable', className)}>
      {blocks.map((block, index) =>
        block.kind === 'list' ? (
          // biome-ignore lint/suspicious/noArrayIndexKey: the notes never reorder
          <ul key={index} className={styles.list}>
            {block.items.map((item, itemIndex) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: the notes never reorder
              <li key={itemIndex}>{item}</li>
            ))}
          </ul>
        ) : (
          // biome-ignore lint/suspicious/noArrayIndexKey: the notes never reorder
          <p key={index}>{block.text}</p>
        ),
      )}
    </div>
  );
}
