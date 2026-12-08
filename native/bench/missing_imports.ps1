# Which imported DLL functions of an exe this Windows can't resolve (exit code 0xC0000139,
# STATUS_ENTRYPOINT_NOT_FOUND, means at least one). Needs dumpbin (Visual Studio build tools).
param([Parameter(Mandatory)] [string] $Exe)
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -property installationPath
$dumpbin = Get-ChildItem "$vs\VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe" | Select-Object -First 1
Add-Type -Namespace W -Name K -MemberDefinition @'
[DllImport("kernel32", SetLastError=true, CharSet=CharSet.Unicode)] public static extern System.IntPtr LoadLibraryW(string n);
[DllImport("kernel32", SetLastError=true, CharSet=CharSet.Ansi)] public static extern System.IntPtr GetProcAddress(System.IntPtr h, string n);
'@
$dll = $null
$missing = 0
foreach ($line in & $dumpbin.FullName /imports $Exe) {
  if ($line -match '^\s{4}(\S+\.(dll|DLL))\s*$') { $dll = $Matches[1]; $h = [W.K]::LoadLibraryW($dll); if ($h -eq [IntPtr]::Zero) { "MISSING DLL $dll"; $missing++ }; continue }
  if ($dll -and $h -ne [IntPtr]::Zero -and $line -match '^\s+[0-9A-F]+\s+(\w+)\s*$') {
    if ([W.K]::GetProcAddress($h, $Matches[1]) -eq [IntPtr]::Zero) { "MISSING $dll!$($Matches[1])"; $missing++ }
  }
}
"$missing missing"
