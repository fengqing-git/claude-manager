// Whether a paste is meant as words or as files. A sheet or a document puts a picture of what was
// copied beside its words, a browser may put one beside its address, and a folder gives the files.

/** A picture that came as bytes has the web view's own name; one from a folder has its real one. */
const UNNAMED = /^(image\.\w+)?$/i;
/** Stands for a picture in the text beside it, or has no width: nobody copied it for its words. */
const UNSEEN = /\u200b|\u200c|\u200d|\u2060|\ufeff|\ufffc/g;
/** Only where a picture came from: one link, or one path. */
const ADDRESS = /^(?:(?:https?|file|data|blob):\S*|(?:~?\/|[a-z]:\\)[^\n]*)$/i;

/** The words are what was copied, any picture with them only how they looked. */
export function pastesWords(data: {
  files: ArrayLike<File>;
  getData: (type: string) => string;
}): boolean {
  const isPicture = (file: File) => file.type.startsWith('image/') && UNNAMED.test(file.name);
  if (!Array.from(data.files).every(isPicture)) return false;
  const words = data.getData('text/plain').replace(UNSEEN, '').trim();
  return words !== '' && !ADDRESS.test(words);
}
