"""Fail before producing ambiguous native capture edits."""


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous managed capture anchor")
    return source.replace(before, after, 1)


def include(source, own, header):
    return once(source, '#include "' + own + '"', '#include "' + own + '"\n#include "' + header + '"')


def within(source, start, finish, change):
    if source.count(start) != 1:
        raise ValueError("Missing managed capture method")
    prefix, remaining = source.split(start, 1)
    if finish not in remaining:
        raise ValueError("Missing managed capture method boundary")
    body, suffix = remaining.split(finish, 1)
    return prefix + start + change(body) + finish + suffix
