"""Refuses a build whose code realigns the stack pointer after `entry` without `movsp`.

    xtensa-esp32s3-elf-objdump -d ELF | check_stack.py

LLVM's Xtensa backend realigns the stack for over-aligned locals (std's channels: 64 bytes) with
a plain `add a1, a1, ...` right after `entry`. An interrupt between the two leaves the caller's
saved registers where the return won't find them, so the caller resumes with garbage: the
serial-update crash (src/queue.rs). Exits 1, naming the functions, if there are any.
"""
import re, sys

function, recent, found = None, [], []
for line in sys.stdin:
    header = re.match(r"^[0-9a-f]{8} <(.*)>:", line)
    if header:
        function, recent = header.group(1), []
        continue
    insn = re.match(r"^\s*([0-9a-f]{8}):\s+(?:[0-9a-f]{4,6}\s+)?([a-z][a-z0-9.]*)\s*([^<]*)", line)
    if not insn:
        continue
    address, mnemonic, operands = insn.group(1), insn.group(2), [o.strip() for o in insn.group(3).split(",")]
    recent = (recent + [(mnemonic, operands)])[-8:]
    # The realignment: the misalignment (`and x, a1, mask`) added to or taken off a1 (`add a1, a1, x'`).
    if mnemonic in ("add", "add.n", "sub") and operands[:2] == ["a1", "a1"] \
            and any(m == "and" and len(o) == 3 and o[1] == "a1" for m, o in recent[:-1]) \
            and any(m == "entry" for m, _ in recent[:-1]):
        found.append((address, function))

for address, function in found:
    print(f"stack realigned without movsp at {address} in {function}", file=sys.stderr)
if found:
    print("check_stack: refusing this build (see src/queue.rs): take the over-aligned value off that function's stack", file=sys.stderr)
    sys.exit(1)
print("check_stack: no stack realignment")
