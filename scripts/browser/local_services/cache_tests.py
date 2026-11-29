"""Append deterministic deferred-Mojo cache access regression tests."""

from pathlib import Path

PATHS = ("third_party/blink/renderer/modules/cache_storage/cache_test.cc",)
HERE = Path(__file__).resolve().parent


def apply(path, source, once):
    if path not in PATHS:
        raise ValueError("Unknown cache regression source: " + path)
    include = '#include "third_party/blink/renderer/modules/cache_storage/cache.h"\n'
    source = once(source, include, include + '''
#include "mojo/public/cpp/bindings/receiver.h"
#include "mojo/public/cpp/bindings/remote.h"
#include "third_party/blink/renderer/core/loader/cm_local_service_fetch.h"
#include "third_party/blink/renderer/modules/cache_storage/cache_storage.h"
#include "third_party/blink/renderer/bindings/modules/v8/v8_multi_cache_query_options.h"
''')
    end = "\n}  // namespace\n\n}  // namespace blink\n"
    return once(source, end, "\n" + (HERE / "cm_local_cache_race_tests.cc").read_text() + end)
