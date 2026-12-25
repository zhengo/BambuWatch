# Optional development setup for this PC. Nothing here runs with BambuWatch.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$root=(New-Item -ItemType Directory -Path .tools -Force).FullName
$env:CARGO_HOME=Join-Path $root 'cargo'
$env:RUSTUP_HOME=Join-Path $root 'rustup'
if (-not (Test-Path '.tools\cargo\bin\cargo.exe')) {
    $url='https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe'
    curl.exe -fsSL --retry 2 $url -o .tools\rustup-init.exe
    $hash = (curl.exe -fsSL "$url.sha256").Split(" ")[0]
    if ((Get-FileHash .tools\rustup-init.exe -Algorithm SHA256).Hash -ne $hash) { throw "rustup SHA-256 mismatch" }
    & .\.tools\rustup-init.exe --no-modify-path -y --profile minimal --default-toolchain 1.101.0 --default-host x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw "rustup failed" }
}
if (-not (Test-Path '.tools\sdk\c\um\x64\kernel32.lib')) {
    $pkg='microsoft.windows.sdk.cpp.x64'
    $ver='10.0.26100.9457'
    curl.exe -fsSL --retry 2 -o .tools\sdk.zip "https://api.nuget.org/v3-flatcontainer/$pkg/$ver/$pkg.$ver.nupkg"
    if ((Get-FileHash .tools\sdk.zip -Algorithm SHA256).Hash -ne '52BD17C63D3B6D268F385C358F34D0EB595B9C1DEB3273855ABD2EC5C095D132') { throw 'Windows SDK SHA-256 mismatch' }
    New-Item -Type Directory .tools\sdk -Force | Out-Null
    tar.exe -xf .tools\sdk.zip -C .tools\sdk c/um/x64 c/ucrt/x64
    if ($LASTEXITCODE -ne 0) {throw 'SDK extraction failed'}
}
if (-not (Test-Path '.tools\headers\c\Include\10.0.26100.0\ucrt\stdio.h')) {
    $pkg='microsoft.windows.sdk.cpp'
    $ver='10.0.26100.9457'
    if (!(Test-Path '.tools\headers.zip')) {
        curl.exe -fsSL --retry 2 -o .tools\headers.zip "https://api.nuget.org/v3-flatcontainer/$pkg/$ver/$pkg.$ver.nupkg"
        if ($LASTEXITCODE) { throw 'SDK download failed' }
    }
    if ((Get-FileHash .tools\headers.zip -Algorithm SHA256).Hash -ne '1C8B332ABBA402808880DDBA4D70E663F834DED44CF4771A2C191E9485E7CDCD') {
        throw 'Windows SDK header SHA-256 mismatch'
    }
    New-Item -ItemType Directory .tools\headers -Force | Out-Null
    tar.exe -xf .tools\headers.zip -C .tools\headers c/Include
    if ($LASTEXITCODE) { throw 'Windows SDK header extraction failed' }
}
& .\build.ps1 fetch
