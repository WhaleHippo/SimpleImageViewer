[CmdletBinding()]
param(
    [string]$Executable = 'release/SimpleImageViewer.exe',
    [int]$TimeoutSeconds = 60
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:OS -ne 'Windows_NT') { throw 'The native launch smoke test requires Windows.' }
$sourceExecutable = (Resolve-Path -LiteralPath $Executable).Path
$temporaryRoot = Join-Path ([IO.Path]::GetTempPath()) ("Simple Image Viewer smoke " + [guid]::NewGuid().ToString('N'))
$firstProcess = $null
$secondProcess = $null

# tauri-plugin-single-instance uses <identifier>-sim on Windows. Detect an
# existing viewer before launching so this smoke test cannot send test files to
# a user's running instance (including an EXE the user has renamed).
$config = Get-Content -LiteralPath (Join-Path $PSScriptRoot '../src-tauri/tauri.conf.json') -Raw | ConvertFrom-Json
$existingMutex = $null
try { $existingMutex = [Threading.Mutex]::OpenExisting("$($config.identifier)-sim") }
catch [Threading.WaitHandleCannotBeOpenedException] { }
if ($null -ne $existingMutex) {
    $existingMutex.Dispose()
    throw 'Close the running Simple Image Viewer before running its native smoke test.'
}

# The single-instance plugin also owns a visible utility window. Process.MainWindowTitle
# chooses one visible ownerless window, so enumerate this exact PID's windows instead.
if (-not ('SimpleImageViewerSmoke.WindowTitles' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

namespace SimpleImageViewerSmoke {
    public static class WindowTitles {
        private delegate bool EnumWindowsCallback(IntPtr window, IntPtr parameter);
        [DllImport("user32.dll")]
        private static extern bool EnumWindows(EnumWindowsCallback callback, IntPtr parameter);
        [DllImport("user32.dll")]
        private static extern bool IsWindowVisible(IntPtr window);
        [DllImport("user32.dll")]
        private static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern int GetWindowText(IntPtr window, StringBuilder title, int capacity);

        public static string[] Read(int processId) {
            var titles = new List<string>();
            EnumWindows((window, parameter) => {
                uint owner;
                GetWindowThreadProcessId(window, out owner);
                if (owner == (uint)processId && IsWindowVisible(window)) {
                    var title = new StringBuilder(2048);
                    GetWindowText(window, title, title.Capacity);
                    titles.Add(title.ToString());
                }
                return true;
            }, IntPtr.Zero);
            return titles.ToArray();
        }
    }
}
'@
}

function Wait-ImageTitle([Diagnostics.Process]$Process, [string]$Filename) {
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    $expected = "$Filename $([char]0x2014) Simple Image Viewer"
    $titles = @()
    do {
        $Process.Refresh()
        if ($Process.HasExited) { throw "Viewer exited early with code $($Process.ExitCode). Check WebView2 Runtime installation." }
        $titles = [SimpleImageViewerSmoke.WindowTitles]::Read($Process.Id)
        if ($titles -ccontains $expected) { return }
        Start-Sleep -Milliseconds 200
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Viewer did not display '$Filename'. Last window titles: $($titles -join ' | ')"
}

try {
    $binaryDirectory = Join-Path $temporaryRoot 'standalone binary'
    # Construct Hangul explicitly so Windows PowerShell 5 also handles this file
    # correctly when the repository is checked out as UTF-8 without a BOM.
    $hangul = "$([char]0xd55c)$([char]0xae00)"
    $imageDirectory = Join-Path $temporaryRoot "$hangul images"
    New-Item -ItemType Directory -Path $binaryDirectory, $imageDirectory | Out-Null
    $isolatedExecutable = Join-Path $binaryDirectory 'SimpleImageViewer.exe'
    Copy-Item -LiteralPath $sourceExecutable -Destination $isolatedExecutable
    & (Join-Path $PSScriptRoot 'test-registration-windows.ps1') -Executable $isolatedExecutable
    $firstName = "$hangul photo 2.png"
    $secondName = "$hangul photo 10.png"
    $firstImage = Join-Path $imageDirectory $firstName
    $secondImage = Join-Path $imageDirectory $secondName
    Add-Type -AssemblyName System.Drawing
    $bitmap = [Drawing.Bitmap]::new(32, 24)
    try {
        $bitmap.SetPixel(0, 0, [Drawing.Color]::CornflowerBlue)
        $bitmap.Save($firstImage, [Drawing.Imaging.ImageFormat]::Png)
        $bitmap.SetPixel(0, 0, [Drawing.Color]::Coral)
        $bitmap.Save($secondImage, [Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $bitmap.Dispose()
    }

    # A different working directory catches accidental dependencies on local
    # frontend files. There is exactly one executable and no adjacent DLLs.
    $firstProcess = Start-Process -FilePath $isolatedExecutable -ArgumentList ('"' + $firstImage + '"') -WorkingDirectory $temporaryRoot -PassThru
    Wait-ImageTitle $firstProcess $firstName
    Write-Host 'PASS: isolated EXE opened an image with Hangul and spaces in its path.'

    $secondProcess = Start-Process -FilePath $isolatedExecutable -ArgumentList ('"' + $secondImage + '"') -WorkingDirectory $temporaryRoot -PassThru
    if (-not $secondProcess.WaitForExit(15000)) { throw 'Second instance did not forward its file and exit.' }
    if ($secondProcess.ExitCode -ne 0) { throw "Second instance failed with code $($secondProcess.ExitCode)." }
    Wait-ImageTitle $firstProcess $secondName
    Write-Host 'PASS: a second file launch reused the existing viewer and displayed the new image.'
} finally {
    foreach ($process in @($secondProcess, $firstProcess)) {
        if ($null -ne $process) {
            $process.Refresh()
            if (-not $process.HasExited) {
                $null = $process.CloseMainWindow()
                if (-not $process.WaitForExit(3000)) { $process.Kill(); $process.WaitForExit() }
            }
            $process.Dispose()
        }
    }
    if (Test-Path -LiteralPath $temporaryRoot) { Remove-Item -LiteralPath $temporaryRoot -Recurse -Force }
}
