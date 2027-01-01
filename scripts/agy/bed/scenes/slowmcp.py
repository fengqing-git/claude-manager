"""A tool of a server that we bring along: agy gives it up after three minutes.

Relied on by our own tools, some of which take longer and so belong in agy's own settings (`slow_config`)."""
# slow: it waits for that
from bed.slow import tried

tried("slowmcp", takes=200)
