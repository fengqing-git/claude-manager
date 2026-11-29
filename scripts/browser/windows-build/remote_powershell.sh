#!/bin/bash
# Runs the PowerShell script on stdin on the Windows test PC (the SSH shell is cmd.exe).
# Usage: CM_WINDOWS_TEST_HOST=<user>@<host> remote_powershell.sh < script.ps1
set -euo pipefail
host="${CM_WINDOWS_TEST_HOST:?set CM_WINDOWS_TEST_HOST to the test PC as <user>@<host>}"
if [[ ! $host =~ ^[A-Za-z0-9._-]+@[A-Za-z0-9.:-]+$ ]]; then
    printf 'CM_WINDOWS_TEST_HOST must look like <user>@<host>.\n' >&2
    exit 2
fi
script=$(cat)
payload=$(printf '%s' "$script" | base64 | tr -d '\r\n')
bootstrap='$ErrorActionPreference="Stop"; $ProgressPreference="SilentlyContinue"; $source=[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String([Console]::In.ReadToEnd())); & ([ScriptBlock]::Create($source))'
encoded=$(printf '%s' "$bootstrap" | iconv -t UTF-16LE | base64 | tr -d '\r\n')
printf '%s' "$payload" | ssh -o ConnectTimeout=10 -- "$host" "powershell -NoProfile -NonInteractive -EncodedCommand $encoded"
