#!/usr/bin/env python3
"""The part of the nightly mutation run a file belongs to (OP-02).

File names on standard input, one a line; prints those whose SHA-256 (of
the name in UTF-8, as a number) modulo 8 is the part given as the one
argument, in the given order. A part does not change when files are added.
Another argument: exit 2, no output.
"""

import hashlib
import sys


def main() -> int:
    if len(sys.argv) != 2 or sys.argv[1] not in [str(part) for part in range(8)]:
        return 2
    part = int(sys.argv[1])
    for line in sys.stdin:
        name = line.rstrip("\n")
        if not name:
            continue
        if int(hashlib.sha256(name.encode()).hexdigest(), 16) % 8 == part:
            print(name)
    return 0


if __name__ == "__main__":
    sys.exit(main())
