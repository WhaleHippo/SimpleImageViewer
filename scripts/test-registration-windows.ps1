[CmdletBinding()]
param([Parameter(Mandatory = $true)][string]$Executable)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:OS -ne 'Windows_NT') { throw 'The registration smoke test requires Windows.' }
$executablePath = (Resolve-Path -LiteralPath $Executable).Path
$registry = [Microsoft.Win32.Registry]::CurrentUser
$appName = 'Simple Image Viewer'
$progId = 'SimpleImageViewer.Image'
$appKey = 'Software\SimpleImageViewer'
$progIdKey = "Software\Classes\$progId"
$registrationAttempted = $false
$unregistered = $false

function Has-RegistryValue([string]$Path, [string]$Name) {
    $key = $registry.OpenSubKey($Path)
    if ($null -eq $key) { return $false }
    try { return $key.GetValueNames() -contains $Name } finally { $key.Dispose() }
}

function Get-UserDefaultsSnapshot {
    $values = [ordered]@{}
    $classes = $registry.OpenSubKey('Software\Classes')
    if ($null -ne $classes) {
        try {
            foreach ($extension in ($classes.GetSubKeyNames() | Sort-Object)) {
                if (-not $extension.StartsWith('.')) { continue }
                $key = $classes.OpenSubKey($extension)
                try {
                    if ($key.GetValueNames() -contains '') {
                        $values["Classes/$extension"] = $key.GetValue('', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
                    }
                } finally { $key.Dispose() }
            }
        } finally { $classes.Dispose() }
    }
    $fileExts = $registry.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts')
    if ($null -ne $fileExts) {
        try {
            foreach ($extension in ($fileExts.GetSubKeyNames() | Sort-Object)) {
                $choice = $fileExts.OpenSubKey("$extension\UserChoice")
                if ($null -eq $choice) { continue }
                try {
                    foreach ($name in ($choice.GetValueNames() | Sort-Object)) {
                        $values["UserChoice/$extension/$name"] = $choice.GetValue($name, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
                    }
                } finally { $choice.Dispose() }
            }
        } finally { $fileExts.Dispose() }
    }
    return ConvertTo-Json -InputObject $values -Depth 8 -Compress
}

function Invoke-RegistrationFlag([string]$Flag) {
    $process = Start-Process -FilePath $executablePath -ArgumentList $Flag -PassThru
    try {
        if (-not $process.WaitForExit(15000)) {
            $process.Kill()
            $process.WaitForExit()
            throw "Registration command timed out: $Flag"
        }
        if ($process.ExitCode -ne 0) { throw "Registration command failed: $Flag ($($process.ExitCode))" }
    } finally { $process.Dispose() }
}

# Never overwrite or remove a registration created by the user. This includes
# leftover OpenWithProgids entries even when RegisteredApplications is missing.
foreach ($path in @($appKey, $progIdKey)) {
    $key = $registry.OpenSubKey($path)
    if ($null -ne $key) {
        $key.Dispose()
        Write-Host "SKIP: an existing Simple Image Viewer registration is present ($path)."
        return
    }
}
if (Has-RegistryValue 'Software\RegisteredApplications' $appName) {
    Write-Host 'SKIP: Simple Image Viewer is already in RegisteredApplications.'
    return
}
$existingExtensions = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
$existingOpenWith = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
$classes = $registry.OpenSubKey('Software\Classes')
if ($null -ne $classes) {
    try {
        foreach ($extension in $classes.GetSubKeyNames()) {
            if (-not $extension.StartsWith('.')) { continue }
            $null = $existingExtensions.Add($extension)
            $key = $classes.OpenSubKey("$extension\OpenWithProgids")
            if ($null -eq $key) { continue }
            try {
                $null = $existingOpenWith.Add($extension)
                if ($key.GetValueNames() -contains $progId) {
                    Write-Host "SKIP: an existing Simple Image Viewer OpenWithProgids entry is present ($extension)."
                    return
                }
            } finally { $key.Dispose() }
        }
    } finally { $classes.Dispose() }
}

$beforeDefaults = Get-UserDefaultsSnapshot
$registeredExtensions = @()
try {
    $registrationAttempted = $true
    Invoke-RegistrationFlag '--register-app'
    $apps = $registry.OpenSubKey('Software\RegisteredApplications')
    if ($null -eq $apps) { throw 'RegisteredApplications was not created.' }
    try {
        if ($apps.GetValue($appName) -ne "$appKey\Capabilities") { throw 'RegisteredApplications points to the wrong capabilities key.' }
    } finally { $apps.Dispose() }
    $command = $registry.OpenSubKey("$progIdKey\shell\open\command")
    if ($null -eq $command) { throw 'The image open command was not registered.' }
    try {
        if ($command.GetValue('') -cne ('"' + $executablePath + '" "%1"')) { throw 'The registered command does not quote the EXE and image path correctly.' }
    } finally { $command.Dispose() }
    $associations = $registry.OpenSubKey("$appKey\Capabilities\FileAssociations")
    if ($null -eq $associations) { throw 'File association capabilities were not created.' }
    try {
        $registeredExtensions = @($associations.GetValueNames())
        foreach ($extension in @('.jpg', '.jpeg', '.png', '.webp')) {
            if ($registeredExtensions -notcontains $extension) { throw "Missing support registration: $extension" }
        }
        foreach ($extension in $registeredExtensions) {
            if ($associations.GetValue($extension) -ne $progId) { throw "Wrong ProgID for $extension" }
            if (-not (Has-RegistryValue "Software\Classes\$extension\OpenWithProgids" $progId)) { throw "Missing OpenWithProgids entry for $extension" }
        }
    } finally { $associations.Dispose() }
    if ((Get-UserDefaultsSnapshot) -cne $beforeDefaults) { throw 'Registration changed existing user default associations.' }

    Invoke-RegistrationFlag '--unregister-app'
    $unregistered = $true
    foreach ($path in @($appKey, $progIdKey)) {
        $key = $registry.OpenSubKey($path)
        if ($null -ne $key) { $key.Dispose(); throw "Registration key was not removed: $path" }
    }
    if (Has-RegistryValue 'Software\RegisteredApplications' $appName) { throw 'RegisteredApplications value was not removed.' }
    foreach ($extension in $registeredExtensions) {
        if (Has-RegistryValue "Software\Classes\$extension\OpenWithProgids" $progId) { throw "OpenWithProgids value was not removed for $extension" }
    }
    if ((Get-UserDefaultsSnapshot) -cne $beforeDefaults) { throw 'Unregistration changed existing user default associations.' }
    Write-Host "PASS: per-user registration/unregistration for $($registeredExtensions.Count) formats preserved default associations."
} finally {
    if ($registrationAttempted -and -not $unregistered) { Invoke-RegistrationFlag '--unregister-app' }
    # Remove only empty keys newly created by this smoke test. Preserve any
    # unrelated values/subkeys, even if they appeared while the test was running.
    foreach ($extension in $registeredExtensions) {
        $extensionPath = "Software\Classes\$extension"
        if (-not $existingOpenWith.Contains($extension)) {
            $parent = $registry.OpenSubKey($extensionPath, $true)
            if ($null -ne $parent) {
                try {
                    $child = $parent.OpenSubKey('OpenWithProgids')
                    if ($null -ne $child) {
                        $empty = $child.ValueCount -eq 0 -and $child.SubKeyCount -eq 0
                        $child.Dispose()
                        if ($empty) { $parent.DeleteSubKey('OpenWithProgids', $false) }
                    }
                } finally { $parent.Dispose() }
            }
        }
        if (-not $existingExtensions.Contains($extension)) {
            $key = $registry.OpenSubKey($extensionPath)
            if ($null -ne $key) {
                $empty = $key.ValueCount -eq 0 -and $key.SubKeyCount -eq 0
                $key.Dispose()
                if ($empty) { $registry.DeleteSubKey($extensionPath, $false) }
            }
        }
    }
}
