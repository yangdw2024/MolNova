# qa-gate.ps1 - MolNova v4.2 严格门禁统一入口
param(
    [Parameter(Position = 0, ValueFromRemainingArguments = $true)]
    [string[]]$GateArgs
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot
$blueprintRoot = Resolve-Path (Join-Path $projectRoot "..\..\v5_blueprint\MolNova_完整核验_全产品无人值守重建包_20261029")
$gateScript = Join-Path $blueprintRoot "50_QA_工具\gate_v2.py"

if (-not (Test-Path $gateScript)) {
    Write-Error "gate_v2.py not found at $gateScript"
    exit 2
}

if (-not $GateArgs -or $GateArgs.Count -eq 0) {
    $GateArgs = @("status")
}

& python $gateScript @GateArgs
exit $LASTEXITCODE
