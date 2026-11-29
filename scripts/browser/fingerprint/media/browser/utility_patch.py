"""Kind-aware reverse aliases retain origin salting and physical IDs internally."""


def apply(source, once):
    source = once(source, """    if (DoesRawMediaDeviceIDMatchHMAC(salt_and_origin, source_id,
                                      device.device_id)) {""", """    if (AccountMediaDeviceMatches(type, salt_and_origin, source_id,
                                   device.device_id)) {""")
    return once(source, """            .Run(GetHMACForRawMediaDeviceID(salt_and_origin, raw_device_id));""", """            .Run(AccountMediaDeviceHmac(blink::mojom::MediaDeviceType::kMediaAudioOutput,
                                        salt_and_origin, raw_device_id));""")
