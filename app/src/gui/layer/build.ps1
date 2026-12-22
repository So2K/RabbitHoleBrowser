# Compiles backdrop.hlsl with the Windows SDK's fxc; run it after changing the shader.
$fxc = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\fxc.exe" | Sort-Object FullName | Select-Object -Last 1
& $fxc.FullName /nologo /O3 /Qstrip_debug /Qstrip_reflect /T vs_4_0 /E VS /Fo "$PSScriptRoot\backdrop.vs.cso" "$PSScriptRoot\backdrop.hlsl"
& $fxc.FullName /nologo /O3 /Qstrip_debug /Qstrip_reflect /T ps_4_0 /E PS /Fo "$PSScriptRoot\backdrop.ps.cso" "$PSScriptRoot\backdrop.hlsl"
