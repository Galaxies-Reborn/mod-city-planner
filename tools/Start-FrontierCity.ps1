#Requires -Version 7.4
[CmdletBinding()]
param([string]$HostExe)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
$artifact = Join-Path $root 'mods/city-planner/frontier_city_server.wasm'
if (!(Test-Path -LiteralPath $artifact -PathType Leaf)) { throw 'Install the City Planner mod in this game folder first.' }
if (!$HostExe) { $HostExe = Join-Path $root '.tools/spacetimedb/2.10.0/bin/spacetimedb-standalone.exe' }
$HostExe = (Resolve-Path -LiteralPath $HostExe).Path
if ((& $HostExe --version) -notmatch 'spacetimedb tool version 2\.10\.0;') {
    throw 'Frontier Municipal requires the SpacetimeDB 2.10.0 standalone server.'
}

$port = 38176
$runtime = Join-Path $root '.local/frontier-city'
function Read-ModuleHash($headers) {
    $result = Invoke-RestMethod -NoProxy -Method Post -Uri "$database/sql" -Headers $headers -ContentType 'text/plain' -Body 'SELECT program_bytes FROM st_module' -TimeoutSec 15
    $hex = $result[0].rows[0][0]
    if ($hex -isnot [string] -or $hex.Length -gt 16777216 -or !$hex.StartsWith('0061736d')) { throw 'Unexpected city module receipt.' }
    return [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Convert]::FromHexString($hex))).ToLowerInvariant()
}

function Read-Publisher($file) {
    return (Get-Content -LiteralPath $file -Raw).Trim() | ConvertTo-SecureString
}

function Read-DatabaseIdentity($info) {
    $identity = $info.database_identity.__identity__
    if ($identity -cnotmatch '^0x[0-9a-f]{64}$') { throw 'Unexpected city database identity.' }
    return $identity
}

$mutex = [Threading.Mutex]::new($false, 'Local\SWGFrontierCity38176')
$locked = $false
try {
    # A second Launch SWG may arrive while the first is verifying or provisioning
    # the realm. Wait for that operation, then verify the resulting host normally.
    try { $locked = $mutex.WaitOne() } catch [Threading.AbandonedMutexException] { $locked = $true }
    foreach ($folder in @((Join-Path $root '.local'), $runtime)) {
        if (!(Test-Path -LiteralPath $folder)) { New-Item -ItemType Directory -Path $folder | Out-Null }
        if ((Get-Item -LiteralPath $folder -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw 'The city runtime path contains a redirected directory.'
        }
    }
    $ownerSid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    & icacls.exe $runtime /inheritance:r /grant:r "*$($ownerSid):(OI)(CI)F" '*S-1-5-18:(OI)(CI)F' | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Unable to protect the city runtime directory.' }

    $data = Join-Path $runtime 'data'
    $private = Join-Path $runtime 'host.pk8'
    $public = Join-Path $runtime 'host.pub'
    $receipt = Join-Path $runtime 'host.json'
    $module = Join-Path $runtime 'module.json'
    $pending = Join-Path $runtime 'module-pending.json'
    $publisher = Join-Path $runtime 'publisher.dpapi'
    foreach ($path in @($data, $private, $public, $receipt, $module, $pending, $publisher)) {
        if ((Test-Path -LiteralPath $path) -and
            ((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'The city server runtime contains a redirected path.'
        }
    }
    $previousHostRunning = $false
    if (Test-Path -LiteralPath $receipt) {
        $record = Get-Content -LiteralPath $receipt -Raw | ConvertFrom-Json
        if ($null -ne $record.port) { $port = [int]$record.port }
        if ($port -lt 38176 -or $port -gt 38199) { throw 'Invalid recorded city port.' }
        $recorded = Get-Process -Id $record.pid -ErrorAction SilentlyContinue
        $previousHostRunning = $recorded -and $recorded.StartTime.ToUniversalTime().Ticks -eq [long]$record.start_ticks
    }
    $used = [Net.NetworkInformation.IPGlobalProperties]::GetIPGlobalProperties().GetActiveTcpListeners().Port
    if (!$previousHostRunning -and $port -in $used) {
        # Another install can take the old port while this realm is offline.
        # Restart our own data and keys on a free loopback port.
        $port = 38176..38199 | Where-Object { $_ -notin $used } | Select-Object -First 1
        if (!$port) { throw 'No local city realm port is available.' }
    }
    $endpoint = "http://127.0.0.1:$port"
    $database = "$endpoint/v1/database/swg-frontier-city-v1"
    $listeners = @(Get-NetTCPConnection -State Listen -LocalPort $port -ErrorAction SilentlyContinue)
    if ($listeners.Count) {
        if (!(Test-Path -LiteralPath $receipt)) { throw 'The city port is in use by another server.' }
        $binding = Get-Content -LiteralPath $receipt -Raw | ConvertFrom-Json
        $process = Get-Process -Id $binding.pid
        # A kit can acquire its own copy of the same pinned host while its realm is running.
        $sameHost = $process.Path -ieq $HostExe -or (
            $process.ProcessName -ieq 'spacetimedb-standalone' -and $process.Path -and
            (Get-FileHash -LiteralPath $process.Path).Hash -eq (Get-FileHash -LiteralPath $HostExe).Hash)
        if (!$sameHost -or $process.StartTime.ToUniversalTime().Ticks -ne [long]$binding.start_ticks -or
            @($listeners | Where-Object { $_.OwningProcess -ne $process.Id -or $_.LocalAddress -ne '127.0.0.1' }).Count) {
            throw 'The city listener does not match this installation.'
        }
    } else {
        if ($previousHostRunning) { throw 'The recorded city host is running without its expected listener.' }
        $hasPrivate = Test-Path -LiteralPath $private
        $hasPublic = Test-Path -LiteralPath $public
        if (!$hasPrivate -and !$hasPublic -and !(Test-Path -LiteralPath $data)) {
            $key = [Security.Cryptography.ECDsa]::Create([Security.Cryptography.ECCurve]::CreateFromFriendlyName('nistP256'))
            try {
                [IO.File]::WriteAllText($private, $key.ExportPkcs8PrivateKeyPem())
                [IO.File]::WriteAllText($public, $key.ExportSubjectPublicKeyInfoPem())
            } finally { $key.Dispose() }
        } elseif (!$hasPrivate -or !$hasPublic) {
            throw 'The city host identity is incomplete. Restore its original key pair.'
        }
        $arguments = @('start', '--listen-addr', "127.0.0.1:$port", '--data-dir', ('"' + $data + '"'),
            '--jwt-priv-key-path', ('"' + $private + '"'), '--jwt-pub-key-path', ('"' + $public + '"'),
            '--page_pool_max_size', '268435456', '--non-interactive')
        $start = @{
            FilePath = $HostExe; ArgumentList = $arguments; WindowStyle = 'Hidden'; WorkingDirectory = $root
            RedirectStandardOutput = (Join-Path $runtime 'host.stdout.log')
            RedirectStandardError = (Join-Path $runtime 'host.stderr.log'); PassThru = $true
        }
        $process = Start-Process @start
        @{ port = $port; pid = $process.Id; start_ticks = $process.StartTime.ToUniversalTime().Ticks.ToString() } |
            ConvertTo-Json | Set-Content -LiteralPath "$receipt.tmp"
        [IO.File]::Move("$receipt.tmp", $receipt, $true)
        $ready = $false
        for ($i = 0; $i -lt 80; $i++) {
            if ($process.HasExited) { throw 'The city host exited. See .local/frontier-city/host.stderr.log.' }
            if (Get-NetTCPConnection -State Listen -LocalAddress '127.0.0.1' -LocalPort $port -ErrorAction SilentlyContinue |
                Where-Object OwningProcess -eq $process.Id) { $ready = $true; break }
            Start-Sleep -Milliseconds 100
        }
        if (!$ready) { throw 'Timed out starting the city host.' }
    }

    $info = Invoke-RestMethod -NoProxy -Uri $database -SkipHttpErrorCheck -StatusCodeVariable status -TimeoutSec 5
    if ($status -eq 200) {
        if (!(Test-Path -LiteralPath $publisher)) { throw 'The city database exists without its publisher identity.' }
        $secret = Read-Publisher $publisher
        try {
            $headers = @{ Authorization = "Bearer $([Net.NetworkCredential]::new('', $secret).Password)" }
            $live = Read-ModuleHash $headers
            if (Test-Path -LiteralPath $module) {
                $pin = Get-Content -LiteralPath $module -Raw | ConvertFrom-Json
                $identity = Read-DatabaseIdentity $info
                $digest = (Get-FileHash -LiteralPath $artifact -Algorithm SHA256).Hash.ToLowerInvariant()
                if (($pin.database -and $pin.database -cne $identity) -or $pin.schema -ne 1) {
                    throw 'The recorded deployment belongs to another city realm.'
                }
                if ($pin.sha256 -cne $live) {
                    $journal = if (Test-Path -LiteralPath $pending) { Get-Content -LiteralPath $pending -Raw | ConvertFrom-Json }
                    if (!$journal -or $journal.database -cne $identity -or $journal.previous -cne $pin.sha256 -or $journal.sha256 -cne $live) {
                        throw 'The running city program differs from its deployment receipt.'
                    }
                }
                if ($live -cne $digest) {
                    # A migration must preserve the schema and all existing cities.
                    # Journal the intent before publishing so a restart can reconcile either result.
                    if ($pin.sha256 -cne $live) { throw 'Finish the interrupted upgrade with its installed package first.' }
                    @{ schema = 1; database = $identity; previous = $live; sha256 = $digest } |
                        ConvertTo-Json | Set-Content -LiteralPath "$pending.tmp"
                    [IO.File]::Move("$pending.tmp", $pending, $true)
                    $published = Invoke-RestMethod -NoProxy -Method Put -Uri ($database + '?clear=false') -Headers $headers -ContentType 'application/wasm' -InFile $artifact -TimeoutSec 60
                    if (!$published.Success -or (Read-ModuleHash $headers) -cne $digest -or (Read-DatabaseIdentity (Invoke-RestMethod -NoProxy -Uri $database)) -cne $identity) {
                        throw 'City Planner could not verify the realm upgrade.'
                    }
                }
                if ($pin.sha256 -cne $digest -or !$pin.database) {
                    @{ schema = 1; database = $identity; sha256 = $digest; host = '2.10.0' } |
                        ConvertTo-Json | Set-Content -LiteralPath "$module.tmp"
                    [IO.File]::Move("$module.tmp", $module, $true)
                }
            } elseif (Test-Path -LiteralPath $pending) {
                $pin = Get-Content -LiteralPath $pending -Raw | ConvertFrom-Json
                if ($pin.schema -ne 1 -or $pin.sha256 -cne $live) { throw 'The interrupted deployment does not match the city database.' }
                @{ schema = 1; database = (Read-DatabaseIdentity $info); sha256 = $live; host = '2.10.0' } |
                    ConvertTo-Json | Set-Content -LiteralPath "$module.tmp"
                [IO.File]::Move("$module.tmp", $module)
            } else { throw 'The city database exists without its deployment receipt.' }
        } finally {
            $headers = $null
            $secret.Dispose()
        }
        if (Test-Path -LiteralPath $pending) { Remove-Item -LiteralPath $pending }
        Write-Output 'Frontier Municipal realm is ready.'
        return
    }
    if ($status -ne 404 -or (Test-Path -LiteralPath $module)) {
        throw 'Could not reconcile the recorded city database. The realm was preserved.'
    }

    $digest = (Get-FileHash -LiteralPath $artifact -Algorithm SHA256).Hash.ToLowerInvariant()
    if (Test-Path -LiteralPath $publisher) {
        $secret = Read-Publisher $publisher
    } else {
        $account = Invoke-RestMethod -NoProxy -Uri "$endpoint/v1/identity" -Method Post -TimeoutSec 10
        $secret = ConvertTo-SecureString $account.token -AsPlainText -Force
        $secret | ConvertFrom-SecureString | Set-Content -LiteralPath "$publisher.tmp" -NoNewline
        [IO.File]::Move("$publisher.tmp", $publisher)
        $account = $null
    }
    try {
        $headers = @{ Authorization = "Bearer $([Net.NetworkCredential]::new('', $secret).Password)" }
        @{ schema = 1; sha256 = $digest } | ConvertTo-Json | Set-Content -LiteralPath "$pending.tmp"
        [IO.File]::Move("$pending.tmp", $pending, $true)
        $published = Invoke-RestMethod -NoProxy -Method Put -Uri ($database + '?clear=false') -Headers $headers -ContentType 'application/wasm' -InFile $artifact -TimeoutSec 60
        if (!$published.Success) { throw 'City module publication failed.' }
        $info = Invoke-RestMethod -NoProxy -Uri $database -TimeoutSec 10
        $deployed = Read-ModuleHash $headers
        if ($digest -ine $deployed) { throw 'The deployed city module differs from the built artifact.' }
        $stage = "$module.tmp"
        @{ schema = 1; database = (Read-DatabaseIdentity $info); sha256 = $digest; host = '2.10.0' } |
            ConvertTo-Json | Set-Content -LiteralPath $stage
        [IO.File]::Move($stage, $module)
        Remove-Item -LiteralPath $pending
    } finally {
        $headers = $null
        $secret.Dispose()
    }
    Write-Output 'Frontier Municipal realm provisioned.'
} finally {
    if ($locked) { $mutex.ReleaseMutex() }
    $mutex.Dispose()
}
