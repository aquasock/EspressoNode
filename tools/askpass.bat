@echo off
rem SSH_ASKPASS helper for the PowerShell tools, mirroring tools/askpass.sh.
rem The password comes from the environment so it is never committed.
echo %ESPRESSO_SSH_PASSWORD%
