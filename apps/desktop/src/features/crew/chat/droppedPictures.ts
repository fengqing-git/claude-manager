import { sniffImageType } from '@/features/claudeChat/composerFiles';
import type { DroppedFile, HostBridge } from '@/ipc/client';

const IMAGE_NAME = /\.(?:png|jpe?g|gif|webp)$/i;

export interface DroppedPictures {
  files: Blob[];
  /** Pictures that could not be read. */
  unreadable: number;
  /** Other files, of which only a path came. */
  unsupported: number;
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
        const type = sniffImageType(new Uint8Array(bytes, 0, 12)) ?? '';
        pictures.files.push(new Blob([bytes], { type }));
      } catch {
        pictures.unreadable += 1;
      }
    }
  }
  return pictures;
}
