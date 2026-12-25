param([string]$Task = 'release')
$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot
if (Test-Path '.tools\cargo\bin\cargo.exe') {
  $env:CARGO_HOME="$PSScriptRoot\.tools\cargo"
  $env:RUSTUP_HOME="$PSScriptRoot\.tools\rustup"
  $env:PATH="$env:CARGO_HOME\bin;$env:PATH"
}
if (Test-Path '.tools\sdk') {
  $vc=(Get-ChildItem 'C:\Program Files\Microsoft Visual Studio\*\*\VC\Tools\MSVC\*' -Directory | Sort-Object Name -Descending | Select-Object -First 1).FullName
  $env:PATH="$vc\bin\Hostx64\x64;$env:PATH"
  $um=(Get-ChildItem .tools\sdk -Recurse -Filter kernel32.lib | Select-Object -First 1).DirectoryName
  $ucrt=(Get-ChildItem .tools\sdk -Recurse -Filter ucrt.lib | Select-Object -First 1).DirectoryName
  $env:LIB="$vc\lib\x64;$um;$ucrt;$env:LIB"
  $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER="$vc\bin\Hostx64\x64\link.exe"
}
if ($Task -in @('release','package')) {
  $env:CARGO_ENCODED_RUSTFLAGS=@('-C','target-feature=+crt-static',"--remap-path-prefix=$PSScriptRoot=.","--remap-path-prefix=$env:USERPROFILE=home") -join [char]31
  cargo build --release --locked
  if($LASTEXITCODE -ne 0) {exit $LASTEXITCODE}
  if ($Task -eq 'package') {
    & "$PSScriptRoot\package.ps1"
    return
  }
  New-Item -Path dist -ItemType Directory -Force | Out-Null
  Copy-Item -LiteralPath target\release\bambuwatch.exe -Destination dist\BambuWatch.exe
  Get-Item dist\BambuWatch.exe | Select-Object Name,Length
} else {
  cargo $Task
  exit $LASTEXITCODE
}
