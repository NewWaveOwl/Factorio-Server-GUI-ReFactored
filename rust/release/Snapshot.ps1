# Single managed Windows instance, standard Go layout. Use a private, new destination.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$GoRoot,
    [Parameter(Mandatory)][string]$Destination,
    [string]$RehearsalDatabase
)
$ErrorActionPreference = 'Stop'
$root = (Get-Item -LiteralPath $GoRoot).FullName.TrimEnd('\')
# PowerShell's current location can differ from the process working directory.
# Resolve once, including a not-yet-created leaf, and validate that same path.
$provider = $drive = $null
$dest = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath(
    $Destination, [ref]$provider, [ref]$drive)
if ($provider.Name -ne 'FileSystem') { throw 'Choose a filesystem destination' }
$dest = [IO.Path]::GetFullPath($dest).TrimEnd('\')
$parent = Get-Item -LiteralPath ([IO.Path]::GetDirectoryName($dest)) -Force
if (!$parent.PSIsContainer -or $dest.StartsWith("$root\", [StringComparison]::OrdinalIgnoreCase) -or
    (Test-Path -LiteralPath $dest)) {
    throw 'Choose a new private directory outside Go'
}
function Confirm-PlainPath([string]$path) {
    $item = Get-Item -LiteralPath $path -Force
    while ($item) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Linked input or destination' }
        if ($item.PSIsContainer) { $item = $item.Parent } else { $item = $item.Directory }
    }
}
Confirm-PlainPath $parent.FullName
Confirm-PlainPath "$root\factorio-server\servers.json"
function Confirm-Stopped {
    if (Get-Process -Name factorio-server-manager,factorio -ErrorAction SilentlyContinue) {
        throw 'Stop Go and Factorio before taking the final snapshot'
    }
    if (Get-ChildItem -LiteralPath $root -Filter 'sqlite.db-*' -Force) {
        throw 'SQLite sidecars present. Obtain a standalone offline database first'
    }
}
function Copy-Branch([string]$relative) {
    $from = Join-Path $root $relative
    if (!(Test-Path -LiteralPath $from -PathType Container)) { return }
    Confirm-PlainPath $from
    $to = Join-Path $dest $relative
    # Reject links before traversal. Never follow a junction into a neighboring game.
    $queue = [Collections.Generic.Stack[string]]::new()
    $queue.Push($from)
    while ($queue.Count) {
        $dir = $queue.Pop()
        if ((Get-Item -LiteralPath $dir -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {throw 'Linked directory'}
        foreach ($item in (Get-ChildItem -LiteralPath $dir -Force)) {
            if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Linked input' }
            if ($item.PSIsContainer) { $queue.Push($item.FullName) }
        }
    }
    & robocopy.exe $from $to /E /COPY:DAT /XJ /R:0 /W:0 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -gt 1) { throw 'Snapshot copy did not complete cleanly' }
}
function Write-Document([string]$name, $value) {
    [IO.File]::WriteAllText((Join-Path $dest $name), (ConvertTo-Json -InputObject $value -Depth 32), [Text.UTF8Encoding]::new($false))
}
$db = Join-Path $root 'sqlite.db'
if ($RehearsalDatabase) { $db = $RehearsalDatabase } else { Confirm-Stopped }
Confirm-PlainPath $db
$catalog = Get-Content -Raw -Encoding UTF8 -LiteralPath "$root\factorio-server\servers.json" | ConvertFrom-Json
if ($catalog.servers.Count -ne 1) { throw 'Expected a single managed server' }
$server = $catalog.servers[0]
$id = $server.id
$version = $server.version
if ($id -notmatch '^[0-9]+$' -or $version -notmatch '^\d+\.\d+\.\d+$') { throw 'Unsupported server or version' }
foreach ($path in $server.paths.PSObject.Properties) {
    if (!$path.Value) { continue }
    if (!$path.Value.StartsWith("$root\",[StringComparison]::OrdinalIgnoreCase)) { throw 'External Go catalog path' }
    $path.Value = $path.Value.Substring($root.Length+1).Replace('\','/')
}
$server.PSObject.Properties.Remove('rcon_pass')
New-Item -ItemType Directory -Path $dest -ErrorAction Stop | Out-Null
Confirm-PlainPath $dest
Copy-Item -LiteralPath $db -Destination "$dest\sqlite.db"
foreach ($branch in @("factorio-server\versions\$version",'mod-library',"fsm-data\backups\$id",
    "factorio-server\instances\$id\config","factorio-server\instances\$id\mods",
    "factorio-server\instances\$id\saves","factorio-server\instances\$id\mod_packs")) {
    Copy-Branch $branch
}
[IO.Directory]::CreateDirectory("$dest\fsm-data") | Out-Null
Write-Document 'factorio-server\servers.json' $catalog
Write-Document 'conf.json' @{servers_root='factorio-server';sq_lite_database_file='sqlite.db';fsm_data_dir='fsm-data'}
if (!$RehearsalDatabase) { Confirm-Stopped }
