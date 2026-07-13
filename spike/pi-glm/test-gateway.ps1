# GLM 网关诊断：列出可用模型 + 发一个最简 chat 请求，判断网关/key/模型是否可用。
# 凭据从环境变量读（不硬编码 key）。
#
# 运行（在项目根目录的 PowerShell 里，任选一种）：
#   iex (gc .\spike\pi-glm\test-gateway.ps1 -Raw)
#      ↑ 一行加载执行，绕过"多行粘贴被逐行拆开" + 绕过执行策略
#   powershell -ExecutionPolicy Bypass -File .\spike\pi-glm\test-gateway.ps1
#
# 前置：$env:GLM_API_KEY、$env:GLM_BASE_URL（必须带 /v1）已设置。

if (-not $env:GLM_API_KEY)  { Write-Host "GLM_API_KEY 未设置，退出" -ForegroundColor Red; return }
if (-not $env:GLM_BASE_URL) { Write-Host "GLM_BASE_URL 未设置，退出" -ForegroundColor Red; return }

$base = $env:GLM_BASE_URL.TrimEnd('/')
Write-Host "=== GLM 网关诊断 ===" -ForegroundColor Cyan
Write-Host "BASE_URL : $base  (应带 /v1)"
Write-Host "MODEL    : glm-5.2"
Write-Host ""

$headers = @{ Authorization = "Bearer $env:GLM_API_KEY" }

# [1] 列出可用模型
Write-Host "--- [1] GET $base/models ---" -ForegroundColor Yellow
try {
    $models = Invoke-RestMethod -Uri "$base/models" -Method Get -Headers $headers
    Write-Host "可用模型:" -ForegroundColor Green
    $models.data | ForEach-Object { Write-Host "  $($_.id)" }
} catch {
    Write-Host "列模型失败 HTTP $($_.Exception.Response.StatusCode.value__)" -ForegroundColor Red
}
Write-Host ""

# [2] 最简 chat 请求（无工具、无系统提示、非流式）—— 判断网关/key/模型是否根本可用
Write-Host "--- [2] POST $base/chat/completions （最简请求）---" -ForegroundColor Yellow
$body = @{ model = "glm-5.2"; messages = @(@{ role = "user"; content = "hi" }); stream = $false } | ConvertTo-Json -Depth 5
try {
    $resp = Invoke-RestMethod -Uri "$base/chat/completions" -Method Post -Headers $headers -ContentType "application/json" -Body $body
    Write-Host ">>> OK：网关活着，最简请求成功" -ForegroundColor Green
    $resp | ConvertTo-Json -Depth 8
} catch {
    $code = $_.Exception.Response.StatusCode.value__
    Write-Host ">>> FAIL：最简请求也失败 HTTP $code" -ForegroundColor Red
    try {
        $reader = New-Object System.IO.StreamReader($_.Exception.Response.GetResponseStream())
        Write-Host $reader.ReadToEnd()
    } catch {
        Write-Host "(无响应体) $($_.Exception.Message)"
    }
}
