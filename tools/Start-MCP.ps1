# Run with Windows PowerShell from the extracted portable folder.
# Each launch pairs one profile and one port. Normal launcher starts stay private.
[CmdletBinding()]
param(
    [string] $ProfileName,
    [ValidateRange(1, 65535)][int] $Port = 47652,
    [switch] $AllowLua
)
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Windows Credential Protection is required.' }
$launcher = Join-Path $PSScriptRoot 'mist.exe'
if (!(Test-Path -LiteralPath $launcher -PathType Leaf)) {
    throw 'Keep this script beside mist.exe.'
}

if (!$ProfileName) { $ProfileName = Read-Host 'Exact saved connection name (case sensitive)' }
if ([string]::IsNullOrWhiteSpace($ProfileName) -or $ProfileName.Trim() -cne $ProfileName) {
    throw 'Enter a connection name without surrounding whitespace.'
}
Write-Host "MCP can read private game output and profile data for $ProfileName."
Write-Host 'Lua access additionally allows commands and code with your Windows account privileges.'
if (!$AllowLua) {
    $AllowLua = (Read-Host 'Type LUA to grant this access, or press Enter for read-only') -ceq 'LUA'
}

# Refuse to replace a live session's local pairing file on this port.
$probe = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, $Port)
try {
    $probe.ExclusiveAddressUse = $true
    $probe.Start()
} catch {
    throw "MCP port $Port unavailable. Close the old session or choose another -Port."
} finally {
    $probe.Stop()
}

$bytes = [byte[]]::new(32)
$rng = [Security.Cryptography.RandomNumberGenerator]::Create()
try { $rng.GetBytes($bytes) } finally { $rng.Dispose() }
$token = [BitConverter]::ToString($bytes).Replace('-', '').ToLowerInvariant()
# ConvertFrom-SecureString without a key uses Windows DPAPI for the current user.
$directory = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'MudClient\MCP'
[void][IO.Directory]::CreateDirectory($directory)
$path = Join-Path $directory "loopback-$Port.dpapi"
$secret = ConvertTo-SecureString -String $token -AsPlainText -Force
try {
    [IO.File]::WriteAllText($path, (ConvertFrom-SecureString -SecureString $secret))
} finally {
    $secret.Dispose()
}

# Leave the parent shell's environment untouched.
$info = [Diagnostics.ProcessStartInfo]::new()
$info.FileName = $launcher
$info.WorkingDirectory = $PSScriptRoot
$info.UseShellExecute = $false
[void]$info.EnvironmentVariables.Remove('MUD_MCP_TAILNET')
$info.EnvironmentVariables['MUD_MCP_PROFILE'] = $ProfileName
$info.EnvironmentVariables['MUD_MCP_PORT'] = [string]$Port
$info.EnvironmentVariables['MUD_MCP_TOKEN'] = $token
$info.EnvironmentVariables['MUD_MCP_LUA'] = if ($AllowLua) { '1' } else { '0' }
Write-Host "Connect to $ProfileName from this launcher. Keep this window open until you finish."
$process = [Diagnostics.Process]::Start($info)
$process.WaitForExit()
if ($process.ExitCode -ne 0) { throw "Portable launcher exited with code $($process.ExitCode)." }
