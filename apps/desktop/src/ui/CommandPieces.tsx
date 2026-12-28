import type { CommandPart } from './commandText';

/** A command, or what else is run or let through, with each character a reader would not see named. */
export function CommandPieces({
  parts,
  hidden,
}: {
  parts: readonly CommandPart[];
  /** The class of such a character's name. */
  hidden: string | undefined;
}) {
  return parts.map((part, index) =>
    part.isHidden ? (
      // biome-ignore lint/suspicious/noArrayIndexKey: pieces of one fixed text.
      <mark key={index} className={hidden}>
        {part.text}
      </mark>
    ) : (
      part.text
    ),
  );
}
