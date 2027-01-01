"""The same with a longer time beside the server in `session/new`: agy does not look at it.

Relied on by where our own server of tools is written down."""
# slow: it waits for that
from bed.slow import tried

tried("slow_field", takes=195, more={"timeoutSeconds": 600, "_meta": {"timeoutSeconds": 600}})
