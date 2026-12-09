<#
.SYNOPSIS
  Signs nano-browse.exe and nano-browse-setup.exe with Microsoft Authenticode.
.DESCRIPTION
  Supports two standard Windows workflows:
  1. Official release signing with an existing OV/EV/Azure Trusted Signing cert in Cert:\CurrentUser\My:
       .\scripts\sign-release.ps1 -Thumbprint "<CERT_THUMBPRINT>"
  2. Optional local developer self-signed certificate for your own machine (explicit opt-in):
       .\scripts\sign-release.ps1 -CreateSelfSigned
.NOTES
  To remove SmartScreen warnings for other PCs downloading over the internet, sign with a
  Microsoft-trusted certificate (Azure Trusted Signing or OV/EV Code Signing CA).
#>
param(
  [string]$Thumbprint = "",
  [switch]$CreateSelfSigned,
  [string]$TimestampServer = "http://timestamp.digicert.com"
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Targets = @(
  (Join-Path $Root "nano-browse.exe"),
  (Join-Path $Root "nano-browse-setup.exe")
)

$cert = $null
if ($Thumbprint) {
  $cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object { $_.Thumbprint -eq $Thumbprint } | Select-Object -First 1
  if (-not $cert) {
    throw "Code-signing certificate with thumbprint '$Thumbprint' was not found in Cert:\CurrentUser\My."
  }
} elseif ($CreateSelfSigned) {
  $cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object { $_.Subject -eq "CN=NanoBrowse Local Developer" } | Select-Object -First 1
  if (-not $cert) {
    $cert = New-SelfSignedCertificate `
      -Type CodeSigningCert `
      -Subject "CN=NanoBrowse Local Developer" `
      -FriendlyName "NanoBrowse Local Code Signing" `
      -CertStoreLocation "Cert:\CurrentUser\My" `
      -NotAfter (Get-Date).AddYears(5)
    Write-Host "Created local code-signing cert: $($cert.Thumbprint)"
  }
  Write-Host "NOTE: For Windows on THIS laptop to trust a self-signed cert, import it into CurrentUser\Root & CurrentUser\TrustedPublisher via certmgr.msc."
} else {
  $cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Select-Object -First 1
  if (-not $cert) {
    Write-Host "No Code Signing certificate found in Cert:\CurrentUser\My."
    Write-Host "Usage:"
    Write-Host "  .\scripts\sign-release.ps1 -Thumbprint '<YOUR_CA_CERT_THUMBPRINT>'"
    Write-Host "  .\scripts\sign-release.ps1 -CreateSelfSigned"
    exit 1
  }
}

foreach ($bin in $Targets) {
  if (-not (Test-Path $bin)) {
    Write-Warning "Skipping missing binary: $bin"
    continue
  }
  $sig = Set-AuthenticodeSignature -FilePath $bin -Certificate $cert -HashAlgorithm SHA256 -TimestampServer $TimestampServer
  Write-Host "$($bin): $($sig.Status) ($($sig.StatusMessage))"
}
