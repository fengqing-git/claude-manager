"""Hash the sole owned upload in a freshly created test VM without returning its bytes."""
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import struct

def inspect(base):
    roots = list(base.glob('cm-paste-*'))
    if len(roots) > 1:
        raise ValueError('unexpected_upload_roots')
    files = []
    for root in roots:
        meta = root.lstat()
        if not stat.S_ISDIR(meta.st_mode) or meta.st_uid != os.getuid() or stat.S_IMODE(meta.st_mode) != 0o700:
            raise ValueError('invalid_upload_root')
        if re.fullmatch(r'cm-paste-[0-9a-f]{32}', root.name) is None:
            raise ValueError('invalid_upload_name')
        for path in root.iterdir():
            meta = path.lstat()
            if len(files) >= 1 or not stat.S_ISREG(meta.st_mode) or meta.st_nlink != 1 or meta.st_uid != os.getuid() or stat.S_IMODE(meta.st_mode) != 0o600 or meta.st_size > 8 * 1024 * 1024:
                raise ValueError('invalid_upload_file')
            if re.fullmatch(r'[0-9a-f]{32}\.png', path.name) is None:
                raise ValueError('invalid_image_name')
            descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
            with os.fdopen(descriptor, 'rb') as image:
                opened = os.fstat(image.fileno())
                data = image.read(8 * 1024 * 1024 + 1)
                after = os.fstat(image.fileno())
                if (opened.st_ino, opened.st_dev, opened.st_nlink, opened.st_size) != (meta.st_ino, meta.st_dev, 1, meta.st_size) or (after.st_size, after.st_mtime_ns) != (opened.st_size, opened.st_mtime_ns):
                    raise ValueError('upload_replaced')
            if len(data) < 24 or len(data) > 8 * 1024 * 1024 or data[:8] != b'\x89PNG\r\n\x1a\n' or data[12:16] != b'IHDR':
                raise ValueError('invalid_png')
            width, height = struct.unpack('>II', data[16:24])
            files.append({'bytes':len(data),'sha256':hashlib.sha256(data).hexdigest(),'width':width,'height':height,'mode':'0600'})
    return {'roots':len(roots),'files':files}


if __name__ == '__main__':
    print(json.dumps(inspect(Path('/tmp')),separators=(',',':')))
