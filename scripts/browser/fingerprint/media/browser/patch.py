"""Checked browser-side virtual media routes; never edit a checkout or start capture."""

from pathlib import Path

if __package__:
    from . import dispatcher_patch, manager_patch, output_patch, stream_patch, utility_patch
else:
    import dispatcher_patch, manager_patch, output_patch, stream_patch, utility_patch

HERE = Path(__file__).resolve().parent
CONTENT = "content/browser/"
ADDITIONS = {
    CONTENT + "media/account_media_devices.h": HERE / "account_media_devices.h",
    CONTENT + "media/account_media_devices.cc": HERE / "account_media_devices.cc",
    CONTENT + "media/account_media_devices_test.cc": HERE / "account_media_devices_test.cc",
}
PATHS = (
    CONTENT + "renderer_host/media/media_devices_manager.cc",
    CONTENT + "renderer_host/media/media_devices_dispatcher_host.cc",
    CONTENT + "renderer_host/media/media_stream_manager.cc",
    CONTENT + "media/media_devices_util.cc",
    CONTENT + "renderer_host/media/audio_output_authorization_handler.cc",
    CONTENT + "renderer_host/media/media_devices_manager.h",
    CONTENT + "renderer_host/media/render_frame_audio_input_stream_factory.cc",
)
HANDLERS = (manager_patch, dispatcher_patch, stream_patch, utility_patch, output_patch)


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous account media browser anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if path not in PATHS:
        raise ValueError("Unknown account media browser target")
    if path == PATHS[5]:
        return manager_patch.apply_header(source, once)
    header = '#include "content/browser/media/account_media_devices.h"'
    if header in source:
        raise ValueError("Account media browser target is already patched")
    first_include = source.index('#include "')
    end = source.index("\n", first_include)
    source = source[:end] + "\n" + header + source[end:]
    if path == PATHS[6]:
        return output_patch.apply_aec(source, once)
    return HANDLERS[PATHS.index(path)].apply(source, once)
