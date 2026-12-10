param(
    [string]$InstallerPath
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows') {
    throw 'Use a disposable GitHub-hosted Windows runner for this test.'
}

$work = Join-Path $env:RUNNER_TEMP ('ofox-authenticode-' + [guid]::NewGuid())
$null = New-Item -ItemType Directory -Path $work
$fixture = Join-Path $work 'unsigned.exe'
$signed = Join-Path $work 'test-signed.exe'
$changed = Join-Path $work 'changed.exe'
$certificate = $null
try {
    if ($InstallerPath) {
        Copy-Item -LiteralPath $InstallerPath -Destination $fixture
    } else {
        # Windows PowerShell compiles a benign test executable without installing anything.
        Add-Type -TypeDefinition 'public static class Fixture { public static void Main() {} }' `
            -OutputAssembly $fixture -OutputType ConsoleApplication
    }

    $unsignedStatus = (Get-AuthenticodeSignature -LiteralPath $fixture).Status
    if ($unsignedStatus -ne 'NotSigned') { throw "Expected an unsigned executable, got $unsignedStatus." }
    Copy-Item -LiteralPath $fixture -Destination $signed
    Write-Host 'Creating a short-lived signing certificate for the isolated runner.'
    $certificate = New-SelfSignedCertificate -Type CodeSigningCert `
        -Subject 'CN=Ofox Desktop Isolated Test Only' -CertStoreLocation 'Cert:\CurrentUser\My' `
        -NotAfter (Get-Date).AddHours(2)
    $publicCertificate = Join-Path $work 'fixture.cer'
    $null = Export-Certificate -Cert $certificate -FilePath $publicCertificate
    Write-Host 'Signing and checking the executable before adding the temporary trust anchor.'
    $null = Set-AuthenticodeSignature -LiteralPath $signed -Certificate $certificate -HashAlgorithm SHA256
    if ((Get-AuthenticodeSignature -LiteralPath $signed).Status -eq 'Valid') {
        throw 'The test certificate was unexpectedly trusted before sandbox setup.'
    }

    # CurrentUser Root can open a trust prompt in a headless Windows session.
    Write-Host 'Trusting the certificate in this disposable runner only.'
    $null = Import-Certificate -FilePath $publicCertificate -CertStoreLocation 'Cert:\LocalMachine\Root'
    $signature = Get-AuthenticodeSignature -LiteralPath $signed
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $certificate.Thumbprint) {
        throw "Sandbox signature verification failed: $($signature.Status)."
    }

    Copy-Item -LiteralPath $signed -Destination $changed
    # Change one authenticated byte in the disposable copy. Never run the fixture.
    $stream = [IO.File]::Open($changed, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite)
    try {
        $stream.Position = 4
        $value = $stream.ReadByte()
        $stream.Position = 4
        $stream.WriteByte([byte]($value -bxor 1))
    } finally {
        $stream.Dispose()
    }
    $changedStatus = (Get-AuthenticodeSignature -LiteralPath $changed).Status
    if ($changedStatus -ne 'HashMismatch') {
        throw "Expected tampered bytes to fail Authenticode verification, got $changedStatus."
    }

    Write-Host 'Authenticode isolated test passed: unsigned input, locally trusted test signature, tamper rejection.'
} finally {
    if ($null -ne $certificate) {
        foreach ($store in @('LocalMachine\Root', 'CurrentUser\My')) {
            $path = "Cert:\$store\$($certificate.Thumbprint)"
            if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path }
        }
    }
    [IO.Directory]::Delete($work, $true)
}
