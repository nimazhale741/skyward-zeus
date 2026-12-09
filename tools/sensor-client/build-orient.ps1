# 编译方向小程序 skyward-orient，并把它和 recovery 主程序打进一个现成的镜像。
#
#   .\build-orient.ps1 -Ndk E:\ndk-r28 -SourceTree E:\skyward\src -Base 旧镜像.img -Out 新镜像.img
#
# 不给 -SourceTree 时跳过第一步，直接用 -Binary 指定的主程序（默认取
# 源码树里编译好的 release 产物）。说明见 docs/自动旋转说明.md。
param(
    [Parameter(Mandatory = $true)] [string] $Ndk,
    [string] $SourceTree,
    [string] $Cargo = 'cargo',
    [Parameter(Mandatory = $true)] [string] $Base,
    [string] $Binary,
    [Parameter(Mandatory = $true)] [string] $Out
)

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
$work = Join-Path (Split-Path -Parent $Out) 'orient-build'
New-Item -ItemType Directory -Path $work -Force | Out-Null

# 1. recovery 主程序
if (-not $Binary) {
    if (-not $SourceTree) { throw '要么给 -SourceTree 现场编译主程序，要么给 -Binary 指定已编译的主程序。' }
    $Binary = Join-Path $SourceTree 'target\aarch64-linux-android\release\skyward'
}
if ($SourceTree) {
    $env:ANDROID_NDK_HOME = $Ndk
    Push-Location $SourceTree
    try {
        & $Cargo ndk -t arm64-v8a --platform 30 build --release --locked -p skyward
        if ($LASTEXITCODE -ne 0) { throw '主程序没有编译成功，镜像未打包。' }
    } finally { Pop-Location }
}
if (-not (Test-Path -LiteralPath $Binary)) { throw "找不到主程序：$Binary" }

# 2. 方向小程序（静态链接，recovery 里直接能运行）
$compiler = Join-Path $Ndk 'toolchains\llvm\prebuilt\windows-x86_64\bin\aarch64-linux-android30-clang++.cmd'
if (-not (Test-Path -LiteralPath $compiler)) { throw "在这个 NDK 里找不到编译器：$compiler" }
$helper = Join-Path $work 'skyward-orient'
& $compiler -std=c++17 -O1 -static-libstdc++ -ldl (Join-Path $here 'skyward_orient.cpp') -o $helper
if ($LASTEXITCODE -ne 0) { throw '方向小程序没有编译成功，镜像未打包。' }

# 3. 打包：以现成镜像为底，只换 system/bin/recovery、放入 system/bin/skyward-orient
& python (Join-Path $here 'pack_orient.py') --base $Base --binary $Binary --helper $helper --out $Out
if ($LASTEXITCODE -ne 0) { throw '打包没有成功。' }

# 4. 核对：分区读回的 SHA-256 应与这里打印的一致
(Get-FileHash -LiteralPath $Out -Algorithm SHA256).Hash.ToLower()
