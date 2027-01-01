"""The same with a server that says all the time that it is still at it: that does not help either.

Relied on by where our own server of tools is written down."""
# slow: it waits for that
from bed.slow import tried

tried("slow_progress", takes=200, way="progress")
