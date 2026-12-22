# Register an existing Windows build for this user. Run again after moving uv3d.exe.
[CmdletBinding()]
param(
    [string]$Executable = (Join-Path $PSScriptRoot '..\target\release\uv3d.exe')
)

$ErrorActionPreference = 'Stop'
$app = Get-Item -LiteralPath $Executable
if ($app.PSIsContainer -or $app.Extension -ne '.exe') {
    throw 'Specify the path to the uv3D executable.'
}
$quoted = '"{0}"' -f $app.FullName
$progId = 'uv3D.Project'
$classes = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Classes')
try {
    $classes.CreateSubKey($progId).SetValue('', 'uv3D Project')
    $classes.CreateSubKey("$progId\DefaultIcon").SetValue('', "$quoted,0")
    $classes.CreateSubKey("$progId\shell\open\command").SetValue('', ($quoted + ' "%1"'))
    $classes.CreateSubKey('.uv\OpenWithProgids').SetValue($progId, [byte[]]@(), [Microsoft.Win32.RegistryValueKind]::None)

    # Keep any existing handler. Windows manages the user's Default Apps choice.
    $current = [Microsoft.Win32.Registry]::GetValue('HKEY_CLASSES_ROOT\.uv', '', '')
    $choice = [Microsoft.Win32.Registry]::GetValue(
        'HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.uv\UserChoice', 'ProgId', '')
    if (-not $current -and -not $choice) {
        $classes.CreateSubKey('.uv').SetValue('', $progId)
    } elseif (($choice -and $choice -ne $progId) -or (-not $choice -and $current -ne $progId)) {
        Write-Warning 'Another app handles .uv files. Use Windows Default Apps to choose uv3D.'
    }
} finally {
    $classes.Dispose()
}

if (-not ('Uv3dShell' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Uv3dShell {
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(int change, uint flags, IntPtr first, IntPtr second);
}
'@
}
# SHCNE_ASSOCCHANGED refreshes cached Explorer icons and file associations.
[Uv3dShell]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
Write-Output "Registered uv3D project files for $quoted."
