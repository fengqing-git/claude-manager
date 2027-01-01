"""The same server in agy's own settings with a longer time: there it counts.

Relied on by our own server of tools, which is written down there."""
# slow: it waits for that
from bed.slow import tried

tried("slow_config", takes=195, in_settings=True)
