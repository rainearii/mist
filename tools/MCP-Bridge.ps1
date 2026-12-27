# MCP stdio entry point. Use -NoProfile -NonInteractive -File and no SSH PTY.
# Use the same Windows account and port as Start-MCP.ps1.
[CmdletBinding()]
param([ValidateRange(1, 65535)][int] $Port = 47652)
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Windows Credential Protection is required.' }

$directory = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'MudClient\MCP'
$path = Join-Path $directory "loopback-$Port.dpapi"
if (!(Test-Path -LiteralPath $path -PathType Leaf)) {
    throw "Run Start-MCP.ps1 -Port $Port under this account first."
}
$active = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'active.json') -Raw | ConvertFrom-Json
$version = [string]$active.current
if ($version -notmatch '^[1-9][0-9]*$') { throw 'Invalid active portable release.' }
$info = [Diagnostics.ProcessStartInfo]::new()
$info.FileName = Join-Path $PSScriptRoot "versions\$version\mist-client.exe"
$info.Arguments = '--mcp-bridge'
$info.WorkingDirectory = $PSScriptRoot
$info.UseShellExecute = $false
$info.EnvironmentVariables['MUD_MCP_PORT'] = [string]$Port
$secret = ConvertTo-SecureString -String ([IO.File]::ReadAllText($path))
try {
    $info.EnvironmentVariables['MUD_MCP_TOKEN'] = [Net.NetworkCredential]::new('', $secret).Password
} finally {
    $secret.Dispose()
}
# Let the native child inherit stdio directly. A PowerShell pipeline would
# decode and encode UTF-8 JSON and could buffer requests until end of input.
$process = [Diagnostics.Process]::Start($info)
$process.WaitForExit()
exit $process.ExitCode
