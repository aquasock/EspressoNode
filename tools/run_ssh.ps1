$env:SSH_ASKPASS = "$PSScriptRoot\askpass.bat"
if (-not $env:ESPRESSO_SSH_PASSWORD) {
    Write-Host "Set ESPRESSO_SSH_PASSWORD first: askpass.bat reads it from the environment."
    exit 1
}
$env:SSH_ASKPASS_REQUIRE = "force"
$env:DISPLAY = "dummy:0"

Write-Host "Running OpenSSH with ASKPASS: $env:SSH_ASKPASS"

& ssh.exe -o StrictHostKeyChecking=no -o UserKnownHostsFile=NUL -o PreferredAuthentications=password youareme@192.168.100.77 "uptime; uname -a"
