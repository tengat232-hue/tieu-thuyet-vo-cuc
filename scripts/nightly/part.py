#!/usr/bin/env python3
"""Prints the file names of standard input that belong to one of 8 parts."""
import hashlib
import sys

if len(sys.argv) != 2 or sys.argv[1] not in list("01234567"):
    sys.exit(2)
for i, line in enumerate(sys.stdin.buffer.read().splitlines()):
    if i % 8 == int(sys.argv[1]):
        sys.stdout.buffer.write(line + b"\n")
