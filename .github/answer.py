"""Runs a command in a terminal of its own and types an answer to its question.

    python3 .github/answer.py y sh -c 'curl ... | sh'

For testing install.sh, which asks the terminal and not stdin.
"""

import os
import pty
import sys

answer, command = sys.argv[1], sys.argv[2:]
pid, terminal = pty.fork()
if pid == 0:
    os.execvp(command[0], command)
seen, answered = b"", False
while True:
    try:
        output = os.read(terminal, 1024)
    except OSError:  # How Linux says that the other end has closed.
        break
    if not output:
        break
    os.write(1, output)
    seen += output
    if not answered and b"[Y/n]" in seen:
        os.write(terminal, answer.encode() + b"\n")
        answered = True
status = os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1])
sys.exit(status if answered else "It did not ask.")
