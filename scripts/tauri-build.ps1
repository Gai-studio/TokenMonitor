. "$PSScriptRoot\env.ps1"

$vsDevCmd = Resolve-VsDevCmd
node .\node_modules\typescript\bin\tsc
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
node .\node_modules\vite\bin\vite.js build
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$cmd = @"
@echo off
call "$vsDevCmd" -arch=x64 -host_arch=x64 >nul
cd /d "$PWD"
npx tauri build
"@

$cmdFile = Join-Path $env:TEMP "token-monitor-tauri-build.cmd"
Set-Content -LiteralPath $cmdFile -Value $cmd -Encoding ASCII
cmd /d /c $cmdFile
exit $LASTEXITCODE
