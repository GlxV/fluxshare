# Run in the Windows user profile that owns the signing key.
param([switch]$Initialize,[string]$Executable,[string]$KeyName=$env:FLUXSHARE_SIGNING_KEY_NAME)
$ErrorActionPreference = 'Stop'
if ([string]::IsNullOrWhiteSpace($KeyName)) { throw 'Set FLUXSHARE_SIGNING_KEY_NAME or supply -KeyName.' }
$name = $KeyName
$publicFile = Join-Path $PSScriptRoot '../apps/client/src-tauri/update-public.bin'
if ($Initialize) {
    if (Test-Path -LiteralPath $publicFile) { throw 'Public key already committed. Do not replace it.' }
    $key = [Security.Cryptography.CngKey]::Create([Security.Cryptography.CngAlgorithm]::ECDsaP256,$name)
} else {
    $key = [Security.Cryptography.CngKey]::Open($name)
}
$signer = [Security.Cryptography.ECDsaCng]::new($key)
try {
    $blob = $key.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)
    [byte[]]$point = @(4) + $blob[8..71]
    if ($Initialize) {
        [IO.File]::WriteAllBytes($publicFile,$point)
        return
    }
    if ([Convert]::ToBase64String($point) -ne [Convert]::ToBase64String([IO.File]::ReadAllBytes($publicFile))) { throw 'Unexpected signing key' }
    $file = Get-Item -LiteralPath $Executable
    $version = (Get-Content (Join-Path $PSScriptRoot '../apps/client/src-tauri/tauri.conf.json') -Raw | ConvertFrom-Json).package.version
    if ($file.Name -cne 'FluxShare.exe' -or $file.VersionInfo.ProductVersion -ne $version) { throw "Expected FluxShare.exe $version" }
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $file.FullName).Hash.ToLowerInvariant()
    $message = [Text.Encoding]::ASCII.GetBytes("FluxShare/windows-x64/v$version/$hash")
    $signature = $signer.SignData($message, [Security.Cryptography.HashAlgorithmName]::SHA256)
    if ($signature.Length -ne 64) { throw 'Invalid signature length' }
    [IO.File]::WriteAllBytes(($file.FullName + '.sig'),$signature)
} finally {
    $signer.Dispose()
    $key.Dispose()
}
