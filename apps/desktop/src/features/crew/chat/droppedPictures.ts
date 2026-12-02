import type { DroppedFile, HostBridge } from '@/ipc/client';

const IMAGE_NAME = /\.(?:png|jpe?g|gif|webp)$/i;

export interface DroppedPictures {
  files: Blob[];
  /** Pictures that could not be read. */
  unreadable: number;
  /** Other files, of which only a path came. */
  unsupported: number;
}

function typeOf(head: Uint8Array): string {
  const text = String.fromCharCode(...head);
  if (text.startsWith('\x89PNG')) return 'image/png';
  if (text.startsWith('\xff\xd8\xff')) return 'image/jpeg';
  if (text.startsWith('GIF8')) return 'image/gif';
  if (text.startsWith('RIFF') && text.slice(8, 12) === 'WEBP') return 'image/webp';
  return '';
}

/** What was dropped, as files; the desktop shell hands over paths, whose pictures it reads. */
export async function readDropped(
  host: Pick<HostBridge, 'readDroppedImage'>,
  dropped: readonly DroppedFile[],
): Promise<DroppedPictures> {
  const pictures: DroppedPictures = { files: [], unreadable: 0, unsupported: 0 };
  for (const { file, path, name } of dropped) {
    if (file) {
      pictures.files.push(file);
    } else if (!path || !IMAGE_NAME.test(name)) {
      pictures.unsupported += 1;
    } else {
      try {
        const bytes = await (await host.readDroppedImage(path)).arrayBuffer();
        pictures.files.push(new Blob([bytes], { type: typeOf(new Uint8Array(bytes, 0, 12)) }));
      } catch {
        pictures.unreadable += 1;
      }
    }
  }
  return pictures;
}
