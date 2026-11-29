"""Protect analysis readbacks without changing the playback bus or raw FFT state."""

PATH = "third_party/blink/renderer/modules/webaudio/realtime_analyser.cc"
HEADER = "third_party/blink/renderer/platform/audio/account_audio_readback.h"


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous analyser privacy anchor")
    return source.replace(before, after, 1)


def transform(source):
    source = once(source, '#include "base/compiler_specific.h"',
                  '#include "base/compiler_specific.h"\n#include "' + HEADER + '"')
    for start, end, domain, value_type, value_name in (
        ("GetFloatFrequencyData", "GetByteFrequencyData", "Frequency", "const float", "linear_value"),
        ("GetByteFrequencyData", "GetFloatTimeDomainData", "Frequency", "const float", "linear_value"),
        ("GetFloatTimeDomainData", "GetByteTimeDomainData", "Time", "float", "value"),
        ("GetByteTimeDomainData", "WriteInput", "Time", "const float", "value"),
    ):
        begin = "void RealtimeAnalyser::" + start + "("
        finish = "void RealtimeAnalyser::" + end + "("
        if source.count(begin) != 1 or source.count(finish) != 1:
            raise ValueError("Missing or ambiguous analyser method")
        prefix, remainder = source.split(begin, 1)
        body, suffix = remainder.split(finish, 1)
        body = once(body, "  DCHECK(destination_array);", """  DCHECK(destination_array);
  AccountAudioReadback account_readback(CurrentAccountFingerprint(),
                                      kAccountAnalyser""" + domain + "Domain);")
        if domain == "Frequency":
            body = once(body, "      const float linear_value = magnitude_buffer_[i];",
                        """      const float linear_value =
          account_readback.Apply(magnitude_buffer_[i], i);""")
        else:
            body = once(body, """      """ + value_type + " " + value_name + """ =
          input_buffer_[(i + write_index - fft_size + kInputBufferSize) %
                        kInputBufferSize];""", """      """ + value_type + " " + value_name + """ = account_readback.Apply(
          input_buffer_[(i + write_index - fft_size + kInputBufferSize) %
                        kInputBufferSize], i);""")
        source = prefix + begin + body + finish + suffix
    return source
