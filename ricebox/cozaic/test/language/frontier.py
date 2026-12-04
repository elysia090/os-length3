"""Shared first refusal in the frozen, unmodified Otter body.

Historical predecessors keep their own diagnostics. The next identity
is the mutable byte offset in the callback's first argument.
"""
reason = "expected an integer value"
position = "21:29"

def marked(source):
    needle = b"each(p + i + 2,"
    assert source.count(needle) == 1
    return source.replace(needle, b"each(p + i @+ 2,", 1)
