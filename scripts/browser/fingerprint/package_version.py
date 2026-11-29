"""Advertise v2 only after checking the built renderer startup capability."""

import stat

FINGERPRINT_READY = b"CM_BROWSER_FINGERPRINT_ALGORITHMS_1_2_V1"


def require_algorithm_v2(module, magic):
    info = module.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
            or getattr(info, "st_file_attributes", 0) & 0x400):
        raise ValueError("Fingerprint algorithms require an ordinary built browser module")
    count, tail = 0, b""
    with module.open("rb") as stream:
        length = len(next(iter(magic)))
        if stream.read(length) not in magic:
            raise ValueError("Fingerprint algorithms require a native browser image")
        while block := stream.read(1024 * 1024):
            data = tail + block
            count += data.count(FINGERPRINT_READY)
            tail = data[-(len(FINGERPRINT_READY) - 1):]
    if count != 1:
        raise ValueError("Rebuild account fingerprint algorithms 1 and 2 before packaging")
