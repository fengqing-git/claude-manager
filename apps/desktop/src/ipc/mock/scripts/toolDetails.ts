// What the plugin adds to a main-loop call that ended without error (`tool_end.detail`), built
// the way it reads the CLI's typed results, for the scripted turns.

export interface MockHunk {
  oldStart: number;
  oldLines: number;
  newStart: number;
  newLines: number;
  lines: readonly string[];
}

/** A 120×72 PNG: three boxes joined by lines, as a small diagram would be. */
export const SMALL_PNG =
  'iVBORw0KGgoAAAANSUhEUgAAAHgAAABICAIAAACyfKYoAAACKElEQVR42u3ZyU6UYRCF4XMfPc/dXiHSICCDgIAMAjIICEiDDaJxiBqHqFHjEDVqvAl3Lt3ol1Siu5KYSiWmzpdn/b8ntf1xqucrOUCr5ws5QOv0Z3KAVu8ncoBW+yM5QLP9gRyg2feeHKDZ/44coHnmLTlIh35DDtAYeE0O0Bh8RQ7QGHpJDtA4+4IcpEM/JweoDz8jB6iPPCUHqI8+IQfp0I/JAWpjj8gBaucekgPUxh+QA9Qm7it+mr6YLZEOfU9hPShiS6A6eVdhOyhmS6B6/o7i97e+ff/xz/4MCtkSqE7dVhgPCtkS6dC3FNaDIrYEqtM3FcaDQrYEKjM3FLaDYrYEKheOFcaDQrYEKrNHCuNBIVsiHfpQYT0oYkugMtdVGA8K2RIozx8obAfFbAmUF/YVtoNO+P67ln5DkQ7dUfDQJzt0569QvrinMB4UsiVQWtxV2A6K2RIoLe0ojAeFbIl06G2F9aCILYHS8pbCeFDIlkDp0qbCeFDIlkBxZUNhOyhmS6C4uq4wHhSyJdKh1xTWgyK2BIprqwrjQSFbAsX1FYXtb/mYLYHC5WWF7aCYLZEOvaSwHhSxJVDYWCQHKGwukAMUtubJAfJX5shBOvQsOUB+e4YcIL8zTQ6Q250iB+nQk+QAuasT5AC5vXFygFxnjBwguz9KDtKhR8gBsgfD5ADZa0PkANnuIDlApjtADpA57CcHyBz1kQNkrrfJATLHveTgF2g9VSZfsszkAAAAAElFTkSuQmCC';

/** The size of `SMALL_PNG` once decoded. */
export const SMALL_PNG_BYTES = 609;

export function bashDetail(stdout: string, stderr = '', note = '') {
  return { kind: 'bash', stdout, stderr, interrupted: false, note, cut: 0 };
}

/** A hunk of the CLI's patch; its line counts follow from the lines' marks. */
export function hunk(oldStart: number, newStart: number, lines: readonly string[]): MockHunk {
  const count = (mark: string) =>
    lines.filter((line) => line.startsWith(' ') || line.startsWith(mark)).length;
  return { oldStart, oldLines: count('-'), newStart, newLines: count('+'), lines };
}

export function patchDetail(path: string, hunks: readonly MockHunk[], created = false) {
  return { kind: 'patch', path, created, cut: 0, hunks };
}

export function sourcesDetail(query: string, sources: readonly { title: string; url: string }[]) {
  return { kind: 'sources', query, sources };
}

export function fetchDetail(url: string, code: number | null, bytes: number | null) {
  return { kind: 'fetch', url, code, bytes };
}

/** `data` is null when the image was too large for the plugin to pass on. */
export function imageDetail(data: string | null, bytes: number) {
  return { kind: 'image', mediaType: 'image/png', data, bytes };
}
