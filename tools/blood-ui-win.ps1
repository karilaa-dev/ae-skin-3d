# Use the same x64 SDK search path for Blood's header checks and Clang.
if (!$env:INCLUDE) {
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    $vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (!$vs) { throw "Install Visual Studio's Desktop development with C++ workload." }
    Import-Module "$vs\Common7\Tools\Microsoft.VisualStudio.DevShell.dll"
    Enter-VsDevShell -VsInstallPath $vs -Arch amd64 -HostArch amd64 -SkipAutomaticLocation | Out-Null
}
if (!$env:INCLUDE) { throw "Missing Windows SDK include directories." }
$env:INCLUDE = "$PSScriptRoot\blood-ui-win;$env:INCLUDE"
$env:BLOOD_CPU = "generic"
