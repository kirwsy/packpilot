# Windows PowerShell 5.1+. Run from any working directory.
$ErrorActionPreference = 'Stop'
& python -I (Join-Path $PSScriptRoot 'visual_regression.py')
exit $LASTEXITCODE
