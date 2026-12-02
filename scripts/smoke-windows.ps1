[CmdletBinding()]
param(
    [string]$Executable = 'release/SimpleImageViewer.exe',
    [int]$TimeoutSeconds = 60
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:OS -ne 'Windows_NT') { throw 'The native launch smoke test requires Windows.' }
$sourceExecutable = (Resolve-Path -LiteralPath $Executable).Path
$reportDirectory = Join-Path (Split-Path -Parent $PSScriptRoot) 'target/portable-verification'
New-Item -ItemType Directory -Force -Path $reportDirectory | Out-Null
$reportPath = Join-Path $reportDirectory 'native-smoke.json'
if (Test-Path -LiteralPath $reportPath) { Remove-Item -LiteralPath $reportPath }
$temporaryRoot = Join-Path ([IO.Path]::GetTempPath()) ("Simple Image Viewer smoke " + [guid]::NewGuid().ToString('N'))
$firstProcess = $null
$secondProcess = $null
$windowHandle = [IntPtr]::Zero
$checks = [Collections.Generic.List[string]]::new()
$testError = $null

# The native single-instance transport uses a local-session mutex. Detect an
# existing viewer before launching, including an executable renamed by the user.
$existingMutex = $null
try { $existingMutex = [Threading.Mutex]::OpenExisting('Local\com.whalehippo.simpleimageviewer-sim') }
catch [Threading.WaitHandleCannotBeOpenedException] { }
if ($null -ne $existingMutex) {
    $existingMutex.Dispose()
    throw 'Close the running Simple Image Viewer before running its native smoke test.'
}

# Inspect and send native events only to windows belonging to the process this
# test launched. No browser, webview, process-name matching, or app test hook.
if (-not ('SimpleImageViewerSmoke.NativeWindow' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

namespace SimpleImageViewerSmoke {
    public static class NativeWindow {
        private delegate bool EnumWindowsCallback(IntPtr window, IntPtr parameter);
        [DllImport("user32.dll")]
        private static extern bool EnumWindows(EnumWindowsCallback callback, IntPtr parameter);
        [DllImport("user32.dll")]
        private static extern bool IsWindowVisible(IntPtr window);
        [DllImport("user32.dll")]
        private static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern int GetWindowText(IntPtr window, StringBuilder title, int capacity);
        [DllImport("user32.dll")]
        private static extern bool PostMessage(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);
        [DllImport("user32.dll")]
        private static extern uint MapVirtualKey(uint code, uint mapType);
        [DllImport("user32.dll")]
        private static extern bool SetForegroundWindow(IntPtr window);
        [DllImport("user32.dll")]
        private static extern bool GetClientRect(IntPtr window, out Rect rect);
        [DllImport("user32.dll")]
        private static extern bool ClientToScreen(IntPtr window, ref Point point);
        [StructLayout(LayoutKind.Sequential)]
        private struct Rect { public int Left, Top, Right, Bottom; }
        [StructLayout(LayoutKind.Sequential)]
        private struct Point { public int X, Y; }

        public static Dictionary<IntPtr, string> Read(int processId) {
            var windows = new Dictionary<IntPtr, string>();
            EnumWindows((window, parameter) => {
                uint owner;
                GetWindowThreadProcessId(window, out owner);
                if (owner == (uint)processId && IsWindowVisible(window)) {
                    var title = new StringBuilder(2048);
                    GetWindowText(window, title, title.Capacity);
                    windows.Add(window, title.ToString());
                }
                return true;
            }, IntPtr.Zero);
            return windows;
        }
        public static void Key(IntPtr window, int virtualKey) {
            SetForegroundWindow(window);
            uint scan = MapVirtualKey((uint)virtualKey, 0);
            int flags = 1 | ((int)scan << 16);
            if (virtualKey >= 0x25 && virtualKey <= 0x28) flags |= 1 << 24;
            if (!PostMessage(window, 0x100, new IntPtr(virtualKey), new IntPtr(flags)) ||
                !PostMessage(window, 0x101, new IntPtr(virtualKey), new IntPtr(unchecked(flags | (int)0xc0000000))))
                throw new InvalidOperationException("Could not post keyboard input to the viewer.");
        }
        public static void Wheel(IntPtr window, int delta) {
            SetForegroundWindow(window);
            Rect rect;
            if (!GetClientRect(window, out rect)) throw new InvalidOperationException("No viewer client bounds.");
            var point = new Point { X = (rect.Right - rect.Left) / 2, Y = (rect.Bottom - rect.Top) / 2 };
            var client = new IntPtr((point.X & 0xffff) | (point.Y << 16));
            if (!PostMessage(window, 0x200, IntPtr.Zero, client)) throw new InvalidOperationException("Could not move the viewer pointer.");
            if (!ClientToScreen(window, ref point)) throw new InvalidOperationException("No viewer screen position.");
            var screen = new IntPtr((point.X & 0xffff) | (point.Y << 16));
            if (!PostMessage(window, 0x20a, new IntPtr(delta << 16), screen)) throw new InvalidOperationException("Could not post wheel input to the viewer.");
        }
    }
}
'@
}

function Get-ImageWindow([Diagnostics.Process]$Process, [string]$Filename) {
    $Process.Refresh()
    if ($Process.HasExited) { throw "Viewer exited early with code $($Process.ExitCode). Check Windows graphics driver support." }
    $prefix = [regex]::Escape("$Filename $([char]0x2014) Simple Image Viewer $([char]0x00b7) ")
    $pattern = '^' + $prefix + '(?<zoom>[0-9]+(?:\.[0-9]+)?)%$'
    $windows = [SimpleImageViewerSmoke.NativeWindow]::Read($Process.Id)
    foreach ($entry in $windows.GetEnumerator()) {
        if ($entry.Value -cmatch $pattern) {
            return @{ Handle = $entry.Key; Title = $entry.Value; Zoom = [double]::Parse($Matches.zoom, [Globalization.CultureInfo]::InvariantCulture) }
        }
    }
    return $null
}

function Wait-ImageWindow([Diagnostics.Process]$Process, [string]$Filename, [scriptblock]$Condition = { param($ImageWindow) $true }) {
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    do {
        $imageWindow = Get-ImageWindow $Process $Filename
        if ($null -ne $imageWindow -and (& $Condition $imageWindow)) { return $imageWindow }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $deadline)
    $titles = [SimpleImageViewerSmoke.NativeWindow]::Read($Process.Id).Values -join ' | '
    throw "Viewer did not display the expected state for '$Filename'. Last titles: $titles"
}

function Assert-StillImage([Diagnostics.Process]$Process, [string]$Filename) {
    # A positive title match immediately after posting an event could be stale.
    # Keep checking across repaint cycles to prove the boundary does not wrap.
    $deadline = [DateTime]::UtcNow.AddMilliseconds(700)
    do {
        if ($null -eq (Get-ImageWindow $Process $Filename)) { throw "Folder navigation unexpectedly left '$Filename'." }
        Start-Sleep -Milliseconds 50
    } while ([DateTime]::UtcNow -lt $deadline)
}

function Record-Pass([string]$Description) {
    $checks.Add($Description)
    Write-Host "PASS: $Description"
}

try {
    $binaryDirectory = Join-Path $temporaryRoot 'standalone binary'
    # Construct Hangul explicitly for Windows PowerShell 5 UTF-8 compatibility.
    $hangul = "$([char]0xd55c)$([char]0xae00)"
    $imageDirectory = Join-Path $temporaryRoot "$hangul images"
    $nestedDirectory = Join-Path $imageDirectory 'nested'
    $outsideDirectory = Join-Path $temporaryRoot 'another folder'
    New-Item -ItemType Directory -Path $binaryDirectory, $imageDirectory, $nestedDirectory, $outsideDirectory | Out-Null
    $isolatedExecutable = Join-Path $binaryDirectory 'SimpleImageViewer.exe'
    Copy-Item -LiteralPath $sourceExecutable -Destination $isolatedExecutable
    & (Join-Path $PSScriptRoot 'test-registration-windows.ps1') -Executable $isolatedExecutable
    $firstName = "$hangul photo 2.png"
    $secondName = "$hangul photo 10.png"
    $outsideName = "$hangul outside.png"
    $firstImage = Join-Path $imageDirectory $firstName
    $secondImage = Join-Path $imageDirectory $secondName
    Add-Type -AssemblyName System.Drawing
    $bitmap = [Drawing.Bitmap]::new(320, 240)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.Clear([Drawing.Color]::CornflowerBlue)
        $bitmap.Save($firstImage, [Drawing.Imaging.ImageFormat]::Png)
        $bitmap.Save((Join-Path $nestedDirectory "$hangul photo 1.png"), [Drawing.Imaging.ImageFormat]::Png)
        $bitmap.Save((Join-Path $outsideDirectory $outsideName), [Drawing.Imaging.ImageFormat]::Png)
        $graphics.Clear([Drawing.Color]::Coral)
        $bitmap.Save($secondImage, [Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $graphics.Dispose()
        $bitmap.Dispose()
    }
    [IO.File]::WriteAllText((Join-Path $imageDirectory 'notes.txt'), 'Not an image')

    $firstProcess = Start-Process -FilePath $isolatedExecutable -ArgumentList ('"' + $firstImage + '"') -WorkingDirectory $temporaryRoot -PassThru
    $window = Wait-ImageWindow $firstProcess $firstName
    $windowHandle = $window.Handle
    Record-Pass 'An isolated EXE decoded an image with Hangul and spaces in its path.'

    [SimpleImageViewerSmoke.NativeWindow]::Key($windowHandle, 0x25)
    Assert-StillImage $firstProcess $firstName
    [SimpleImageViewerSmoke.NativeWindow]::Key($windowHandle, 0x27)
    $null = Wait-ImageWindow $firstProcess $secondName
    [SimpleImageViewerSmoke.NativeWindow]::Key($windowHandle, 0x28)
    Assert-StillImage $firstProcess $secondName
    [SimpleImageViewerSmoke.NativeWindow]::Key($windowHandle, 0x26)
    $null = Wait-ImageWindow $firstProcess $firstName
    Record-Pass 'All four arrow keys navigate in natural order, exclude subdirectories, and clamp at folder boundaries.'

    $beforeZoom = (Wait-ImageWindow $firstProcess $firstName).Zoom
    [SimpleImageViewerSmoke.NativeWindow]::Wheel($windowHandle, 600)
    $zoomed = Wait-ImageWindow $firstProcess $firstName { param($ImageWindow) $ImageWindow.Zoom -gt $beforeZoom }
    [SimpleImageViewerSmoke.NativeWindow]::Wheel($windowHandle, -600)
    $null = Wait-ImageWindow $firstProcess $firstName { param($ImageWindow) $ImageWindow.Zoom -lt $zoomed.Zoom }
    [SimpleImageViewerSmoke.NativeWindow]::Key($windowHandle, 0x31)
    $null = Wait-ImageWindow $firstProcess $firstName { param($ImageWindow) $ImageWindow.Zoom -eq 100 }
    Record-Pass 'Native mouse-wheel input zooms both ways and the 1 key restores actual size.'

    # The second process starts in another folder and passes a relative Unicode
    # filename, testing resolution at the sender and forwarding to the same UI.
    $secondProcess = Start-Process -FilePath $isolatedExecutable -ArgumentList ('"' + $outsideName + '"') -WorkingDirectory $outsideDirectory -PassThru
    if (-not $secondProcess.WaitForExit(15000)) { throw 'Second instance did not forward its file and exit.' }
    if ($secondProcess.ExitCode -ne 0) { throw "Second instance failed with code $($secondProcess.ExitCode)." }
    $null = Wait-ImageWindow $firstProcess $outsideName
    [SimpleImageViewerSmoke.NativeWindow]::Key($windowHandle, 0x27)
    Assert-StillImage $firstProcess $outsideName
    Record-Pass 'A second launch resolves a relative Unicode path, reuses the existing viewer, and replaces the gallery.'
} catch {
    $testError = $_.Exception.Message
    throw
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
    [ordered]@{
        status = $(if ($null -eq $testError) { 'passed' } else { 'failed' })
        testedAt = [DateTime]::UtcNow.ToString('o')
        executable = $sourceExecutable
        sha256 = (Get-FileHash -LiteralPath $sourceExecutable -Algorithm SHA256).Hash.ToLowerInvariant()
        checks = $checks.ToArray()
        error = $testError
    } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $reportPath -Encoding utf8
    if (Test-Path -LiteralPath $temporaryRoot) { Remove-Item -LiteralPath $temporaryRoot -Recurse -Force }
}
