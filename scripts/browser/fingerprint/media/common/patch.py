"""Common fixed media profile additions; private initialization is integrated by root."""

from pathlib import Path

HERE = Path(__file__).resolve().parent
PUBLIC = "third_party/blink/public/common/fingerprinting/"
COMMON = "third_party/blink/common/fingerprinting/"
ADDITIONS = {
    PUBLIC + "account_media_profile.h": HERE / "account_media_profile.h",
    COMMON + "account_media_profile.cc": HERE / "account_media_profile.cc",
    COMMON + "account_media_profile_test.cc": HERE / "account_media_profile_test.cc",
}
PATHS = ()
