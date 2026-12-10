#!/bin/sh
# SSH_ASKPASS helper for non-interactive password logins from the test tools.
# Prints the password from the environment so it never appears on a command
# line or in a committed file. Used by tools/ssh_stall_test.py.
printf '%s\n' "$ESPRESSO_SSH_PASSWORD"
