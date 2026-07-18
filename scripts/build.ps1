. "$PSScriptRoot\env.ps1"
node .\node_modules\typescript\bin\tsc
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
node .\node_modules\vite\bin\vite.js build
exit $LASTEXITCODE
