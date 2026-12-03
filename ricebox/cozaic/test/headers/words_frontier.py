"""Shared current first refusal of the frozen, unmodified Otter body.

Keep each historical test's explicit predecessor diagnostic. All current
expectations refer to this same surviving for-update, not to 21 special cases.
"""
reason = "64-bit integer operation outside scalar transport"
position = "20:38"

def marked(source):
    needle = b"j++) if (starts("
    assert source.count(needle) == 1
    return source.replace(needle, b"j++@) if (starts(", 1)
