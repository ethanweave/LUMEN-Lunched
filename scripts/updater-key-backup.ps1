[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [ValidateSet("Create", "Verify", "Restore", "SelfTest")]
    [string]$Command,
    [string]$ProjectRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path,
    [string]$KeyPath,
    [string]$PasswordDpapiPath,
    [string]$BackupPath,
    [string]$RestoreDirectory,
    [string]$ExpectedVersion
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$backupFormat = "lumen-updater-backup"
$backupVersion = 1
$backupKdf = "PBKDF2-HMAC-SHA256"
$backupCipher = "AES-256-GCM"
$backupIterations = 600000
$saltLength = 16
$nonceLength = 12
$tagLength = 16
$derivedKeyLength = 32
$maxBackupFileBytes = 1024 * 1024
$maxEncryptedPayloadBytes = 64 * 1024
$maxKeyBytes = 16 * 1024
$maxPasswordBytes = 4 * 1024

if (-not ("Lumen.ReleaseOps.SecureStringEncoding" -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Security;
using System.Text;

namespace Lumen.ReleaseOps
{
    public static class SecureStringEncoding
    {
        public static byte[] ToUtf8Bytes(SecureString value)
        {
            IntPtr pointer = Marshal.SecureStringToGlobalAllocUnicode(value);
            char[] characters = new char[value.Length];
            try
            {
                if (characters.Length > 0)
                {
                    Marshal.Copy(pointer, characters, 0, characters.Length);
                }

                byte[] buffer = new byte[Encoding.UTF8.GetMaxByteCount(characters.Length)];
                int count = Encoding.UTF8.GetBytes(characters, 0, characters.Length, buffer, 0);
                if (count == buffer.Length)
                {
                    return buffer;
                }

                byte[] result = new byte[count];
                Buffer.BlockCopy(buffer, 0, result, 0, count);
                Array.Clear(buffer, 0, buffer.Length);
                return result;
            }
            finally
            {
                Array.Clear(characters, 0, characters.Length);
                Marshal.ZeroFreeGlobalAllocUnicode(pointer);
            }
        }
    }
}
'@
}

function ConvertTo-FullPath {
    param([Parameter(Mandatory = $true)][string]$Path)

    if ([string]::IsNullOrWhiteSpace($Path)) {
        throw "A path value is required."
    }
    if ([System.IO.Path]::IsPathRooted($Path)) {
        return [System.IO.Path]::GetFullPath($Path)
    }
    return [System.IO.Path]::GetFullPath((Join-Path (Get-Location).Path $Path))
}

function Resolve-ToolExecutable {
    param(
        [Parameter(Mandatory = $true)][string]$Name,
        [Parameter(Mandatory = $true)][string]$BundledRelativePath
    )

    $command = Get-Command $Name -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if ($null -ne $command) {
        return $command.Source
    }

    $dependenciesRoot = Split-Path (Split-Path $PSHOME -Parent) -Parent
    $bundled = Join-Path $dependenciesRoot $BundledRelativePath
    if (Test-Path -LiteralPath $bundled -PathType Leaf) {
        return (Resolve-Path -LiteralPath $bundled).Path
    }
    throw "$Name is required for the updater signing drill and was not found on PATH or beside the current PowerShell runtime."
}

function Clear-SecretBytes {
    param([AllowNull()][byte[]]$Bytes)

    if ($null -ne $Bytes -and $Bytes.Length -gt 0) {
        [System.Security.Cryptography.CryptographicOperations]::ZeroMemory($Bytes)
    }
}

function Get-RequiredPropertyValue {
    param(
        [Parameter(Mandatory = $true)][object]$Object,
        [Parameter(Mandatory = $true)][string]$Name,
        [Parameter(Mandatory = $true)][string]$Label
    )

    $property = $Object.PSObject.Properties[$Name]
    if ($null -eq $property -or $null -eq $property.Value) {
        throw "$Label is missing required field '$Name'."
    }
    return $property.Value
}

function ConvertFrom-StrictBase64 {
    param(
        [Parameter(Mandatory = $true)][string]$Value,
        [Parameter(Mandatory = $true)][string]$Label
    )

    if (
        $Value.Length -eq 0 -or
        $Value.Length % 4 -ne 0 -or
        $Value -notmatch "^[A-Za-z0-9+/]+={0,2}$"
    ) {
        throw "$Label is not valid base64 data."
    }
    try {
        return ,([Convert]::FromBase64String($Value))
    }
    catch {
        throw "$Label is not valid base64 data."
    }
}

function Get-PackageVersion {
    param([Parameter(Mandatory = $true)][string]$Root)

    $packagePath = Join-Path $Root "package.json"
    if (-not (Test-Path -LiteralPath $packagePath -PathType Leaf)) {
        throw "package.json was not found under $Root."
    }
    $package = Get-Content -LiteralPath $packagePath -Raw | ConvertFrom-Json
    $version = [string](Get-RequiredPropertyValue $package "version" "package.json")
    if ($version -notmatch "^[0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.-]+)?$") {
        throw "package.json contains an invalid version: $version"
    }
    return $version
}

function Get-EmbeddedUpdaterPublicKey {
    param([Parameter(Mandatory = $true)][string]$Root)

    $configPath = Join-Path $Root "src-tauri/tauri.conf.json"
    $config = Get-Content -LiteralPath $configPath -Raw | ConvertFrom-Json
    $plugins = Get-RequiredPropertyValue $config "plugins" "tauri.conf.json"
    $updater = Get-RequiredPropertyValue $plugins "updater" "tauri.conf.json"
    $encodedPublicKey = [string](Get-RequiredPropertyValue $updater "pubkey" "tauri.conf.json")
    $container = ConvertFrom-StrictBase64 $encodedPublicKey "updater public key envelope"
    $utf8 = [System.Text.UTF8Encoding]::new($false, $true)
    try {
        $text = $utf8.GetString($container).Trim()
    }
    catch {
        throw "The embedded updater public key envelope is not valid UTF-8."
    }

    $lines = $text -split "\r?\n"
    if ($lines.Length -ne 2) {
        throw "The embedded updater public key must contain exactly two lines."
    }
    $raw = ConvertFrom-StrictBase64 $lines[1] "embedded updater public key"
    if ($raw.Length -ne 42) {
        throw "The embedded updater public key has an invalid length."
    }
    if ([System.Text.Encoding]::ASCII.GetString($raw, 0, 2) -ne "Ed") {
        throw "The embedded updater public key uses an unsupported algorithm."
    }

    $keyId = [byte[]]::new(8)
    [Array]::Copy($raw, 2, $keyId, 0, $keyId.Length)
    return [pscustomobject]@{
        KeyId = [Convert]::ToHexString($keyId).ToLowerInvariant()
        Encoded = $encodedPublicKey.Trim()
    }
}

function Get-EmbeddedUpdaterKeyId {
    param([Parameter(Mandatory = $true)][string]$Root)

    return (Get-EmbeddedUpdaterPublicKey $Root).KeyId
}

function ConvertFrom-DpapiPasswordPlaintext {
    param([Parameter(Mandatory = $true)][byte[]]$Plaintext)

    if ($Plaintext.Length -eq 0) {
        throw "The DPAPI-protected updater password is empty."
    }

    $utf8Strict = [System.Text.UTF8Encoding]::new($false, $true)
    $validUtf8 = $true
    $utf8Text = $null
    try {
        $utf8Text = $utf8Strict.GetString($Plaintext)
    }
    catch {
        $validUtf8 = $false
    }
    if ($validUtf8 -and -not $utf8Text.Contains([char]0)) {
        return ,([byte[]]$Plaintext.Clone())
    }

    if ($Plaintext.Length % 2 -ne 0) {
        throw "The DPAPI-protected updater password is neither UTF-8 nor UTF-16LE text."
    }
    $utf16Strict = [System.Text.UnicodeEncoding]::new($false, $false, $true)
    try {
        $utf16Text = $utf16Strict.GetString($Plaintext)
    }
    catch {
        throw "The DPAPI-protected updater password is not valid UTF-16LE text."
    }
    if ($utf16Text.Contains([char]0)) {
        throw "The DPAPI-protected updater password contains a NUL character."
    }
    return ,([System.Text.UTF8Encoding]::new($false).GetBytes($utf16Text))
}

function Read-DpapiPasswordUtf8Bytes {
    param([Parameter(Mandatory = $true)][string]$Path)

    $blob = [System.IO.File]::ReadAllBytes($Path)
    try {
        $plaintext = [System.Security.Cryptography.ProtectedData]::Unprotect(
            $blob,
            $null,
            [System.Security.Cryptography.DataProtectionScope]::CurrentUser
        )
    }
    catch {
        throw "The updater password could not be decrypted by the current Windows user and machine."
    }

    try {
        return ,(ConvertFrom-DpapiPasswordPlaintext $plaintext)
    }
    finally {
        Clear-SecretBytes $plaintext
    }
}

function ConvertTo-DpapiPasswordBlob {
    param([Parameter(Mandatory = $true)][string]$PasswordText)

    if ($PasswordText.Contains([char]0)) {
        throw "The updater password contains a NUL character."
    }
    $plaintext = [System.Text.Encoding]::Unicode.GetBytes($PasswordText)
    try {
        return ,([System.Security.Cryptography.ProtectedData]::Protect(
            $plaintext,
            $null,
            [System.Security.Cryptography.DataProtectionScope]::CurrentUser
        ))
    }
    finally {
        Clear-SecretBytes $plaintext
    }
}

function Read-RecoveryPassphraseBytes {
    param(
        [string]$Prompt = "Enter the updater backup passphrase",
        [switch]$Confirm
    )

    $firstSecure = Read-Host -Prompt $Prompt -AsSecureString
    try {
        if ($firstSecure.Length -lt 16) {
            throw "The updater backup passphrase must contain at least 16 characters."
        }
        $first = [Lumen.ReleaseOps.SecureStringEncoding]::ToUtf8Bytes($firstSecure)
    }
    finally {
        $firstSecure.Dispose()
    }

    if (-not $Confirm) {
        return ,$first
    }

    try {
        $secondSecure = Read-Host -Prompt "Confirm the updater backup passphrase" -AsSecureString
        try {
            $second = [Lumen.ReleaseOps.SecureStringEncoding]::ToUtf8Bytes($secondSecure)
        }
        finally {
            $secondSecure.Dispose()
        }

        try {
            if (-not [System.Security.Cryptography.CryptographicOperations]::FixedTimeEquals($first, $second)) {
                throw "The updater backup passphrases do not match."
            }
        }
        finally {
            Clear-SecretBytes $second
        }
        return ,$first
    }
    catch {
        Clear-SecretBytes $first
        throw
    }
}

function New-BackupPayloadBytes {
    param(
        [Parameter(Mandatory = $true)][byte[]]$KeyBytes,
        [Parameter(Mandatory = $true)][byte[]]$PasswordUtf8Bytes,
        [Parameter(Mandatory = $true)][string]$KeyId,
        [Parameter(Mandatory = $true)][string]$Version
    )

    if ($KeyBytes.Length -eq 0 -or $KeyBytes.Length -gt $maxKeyBytes) {
        throw "The updater private key has an invalid size."
    }
    if ($PasswordUtf8Bytes.Length -eq 0 -or $PasswordUtf8Bytes.Length -gt $maxPasswordBytes) {
        throw "The updater password has an invalid size."
    }

    $payload = [pscustomobject][ordered]@{
        format = $backupFormat
        version = $backupVersion
        keyId = $KeyId
        sourceVersion = $Version
        keyBase64 = [Convert]::ToBase64String($KeyBytes)
        passwordBase64 = [Convert]::ToBase64String($PasswordUtf8Bytes)
    } | ConvertTo-Json -Compress -Depth 4
    return ,([System.Text.UTF8Encoding]::new($false).GetBytes($payload))
}

function ConvertFrom-BackupPayloadBytes {
    param(
        [Parameter(Mandatory = $true)][byte[]]$PayloadBytes,
        [Parameter(Mandatory = $true)][string]$ExpectedKeyId
    )

    $utf8 = [System.Text.UTF8Encoding]::new($false, $true)
    try {
        $text = $utf8.GetString($PayloadBytes)
        $payload = $text | ConvertFrom-Json -Depth 8
    }
    catch {
        throw "The decrypted updater backup payload is not valid JSON text."
    }

    $format = [string](Get-RequiredPropertyValue $payload "format" "backup payload")
    $version = [int](Get-RequiredPropertyValue $payload "version" "backup payload")
    $keyId = [string](Get-RequiredPropertyValue $payload "keyId" "backup payload")
    $sourceVersion = [string](Get-RequiredPropertyValue $payload "sourceVersion" "backup payload")
    $keyBytes = ConvertFrom-StrictBase64 ([string](Get-RequiredPropertyValue $payload "keyBase64" "backup payload")) "backup private key"
    $passwordBytes = ConvertFrom-StrictBase64 ([string](Get-RequiredPropertyValue $payload "passwordBase64" "backup payload")) "backup password"

    try {
        if ($format -ne $backupFormat -or $version -ne $backupVersion) {
            throw "The decrypted updater backup payload has an unsupported format."
        }
        if ($keyId -ne $ExpectedKeyId) {
            throw "The decrypted updater backup payload key ID does not match the header."
        }
        if ($keyBytes.Length -eq 0 -or $keyBytes.Length -gt $maxKeyBytes) {
            throw "The decrypted updater private key has an invalid size."
        }
        if ($passwordBytes.Length -eq 0 -or $passwordBytes.Length -gt $maxPasswordBytes) {
            throw "The decrypted updater password has an invalid size."
        }
        try {
            $keyText = $utf8.GetString($keyBytes)
            $passwordText = $utf8.GetString($passwordBytes)
        }
        catch {
            throw "The decrypted updater private key or password is not valid UTF-8."
        }
        if ($keyText.Contains([char]0) -or $passwordText.Contains([char]0)) {
            throw "The decrypted updater private key or password contains a NUL character."
        }

        return [pscustomobject]@{
            KeyText = $keyText
            PasswordText = $passwordText
            KeyId = $keyId
            SourceVersion = $sourceVersion
        }
    }
    finally {
        Clear-SecretBytes $keyBytes
        Clear-SecretBytes $passwordBytes
    }
}

function Get-BackupAadBytes {
    param(
        [Parameter(Mandatory = $true)][string]$KeyId,
        [Parameter(Mandatory = $true)][long]$CreatedAtUnixMs
    )

    $createdText = $CreatedAtUnixMs.ToString([System.Globalization.CultureInfo]::InvariantCulture)
    $text = "$backupFormat|$backupVersion|$KeyId|$createdText|$backupKdf|$backupIterations|$backupCipher"
    return ,([System.Text.UTF8Encoding]::new($false).GetBytes($text))
}

function New-BackupKey {
    param(
        [Parameter(Mandatory = $true)][byte[]]$PassphraseBytes,
        [Parameter(Mandatory = $true)][byte[]]$Salt
    )

    $kdf = [System.Security.Cryptography.Rfc2898DeriveBytes]::new(
        $PassphraseBytes,
        $Salt,
        $backupIterations,
        [System.Security.Cryptography.HashAlgorithmName]::SHA256
    )
    try {
        return ,($kdf.GetBytes($derivedKeyLength))
    }
    finally {
        $kdf.Dispose()
    }
}

function ConvertTo-EncryptedBackupDocument {
    param(
        [Parameter(Mandatory = $true)][byte[]]$PayloadBytes,
        [Parameter(Mandatory = $true)][byte[]]$PassphraseBytes,
        [Parameter(Mandatory = $true)][string]$KeyId,
        [Parameter(Mandatory = $true)][long]$CreatedAtUnixMs
    )

    $salt = [byte[]]::new($saltLength)
    $nonce = [byte[]]::new($nonceLength)
    [System.Security.Cryptography.RandomNumberGenerator]::Fill($salt)
    [System.Security.Cryptography.RandomNumberGenerator]::Fill($nonce)
    $key = New-BackupKey -PassphraseBytes $PassphraseBytes -Salt $salt
    $ciphertext = [byte[]]::new($PayloadBytes.Length)
    $tag = [byte[]]::new($tagLength)
    $aad = Get-BackupAadBytes -KeyId $KeyId -CreatedAtUnixMs $CreatedAtUnixMs
    $aes = [System.Security.Cryptography.AesGcm]::new($key, $tagLength)
    try {
        $aes.Encrypt($nonce, $PayloadBytes, $ciphertext, $tag, $aad)
    }
    finally {
        $aes.Dispose()
        Clear-SecretBytes $key
    }

    return [pscustomobject][ordered]@{
        format = $backupFormat
        version = $backupVersion
        keyId = $KeyId
        createdAtUnixMs = $CreatedAtUnixMs
        kdf = $backupKdf
        iterations = $backupIterations
        cipher = $backupCipher
        salt = [Convert]::ToBase64String($salt)
        nonce = [Convert]::ToBase64String($nonce)
        ciphertext = [Convert]::ToBase64String($ciphertext)
        tag = [Convert]::ToBase64String($tag)
    }
}

function ConvertFrom-EncryptedBackupDocument {
    param(
        [Parameter(Mandatory = $true)][object]$Document,
        [Parameter(Mandatory = $true)][byte[]]$PassphraseBytes
    )

    $format = [string](Get-RequiredPropertyValue $Document "format" "updater backup")
    $version = [int](Get-RequiredPropertyValue $Document "version" "updater backup")
    $keyId = [string](Get-RequiredPropertyValue $Document "keyId" "updater backup")
    $createdAtUnixMs = [long](Get-RequiredPropertyValue $Document "createdAtUnixMs" "updater backup")
    $kdf = [string](Get-RequiredPropertyValue $Document "kdf" "updater backup")
    $iterations = [long](Get-RequiredPropertyValue $Document "iterations" "updater backup")
    $cipher = [string](Get-RequiredPropertyValue $Document "cipher" "updater backup")

    if (
        $format -ne $backupFormat -or
        $version -ne $backupVersion -or
        $kdf -ne $backupKdf -or
        $iterations -ne $backupIterations -or
        $cipher -ne $backupCipher
    ) {
        throw "The updater backup header uses an unsupported format or algorithm."
    }
    if ($keyId -notmatch "^[0-9a-f]{16}$") {
        throw "The updater backup header contains an invalid key ID."
    }
    if ($createdAtUnixMs -le 0) {
        throw "The updater backup header contains an invalid creation time."
    }

    $salt = ConvertFrom-StrictBase64 ([string](Get-RequiredPropertyValue $Document "salt" "updater backup")) "backup salt"
    $nonce = ConvertFrom-StrictBase64 ([string](Get-RequiredPropertyValue $Document "nonce" "updater backup")) "backup nonce"
    $ciphertext = ConvertFrom-StrictBase64 ([string](Get-RequiredPropertyValue $Document "ciphertext" "updater backup")) "backup ciphertext"
    $tag = ConvertFrom-StrictBase64 ([string](Get-RequiredPropertyValue $Document "tag" "updater backup")) "backup authentication tag"
    if (
        $salt.Length -ne $saltLength -or
        $nonce.Length -ne $nonceLength -or
        $ciphertext.Length -eq 0 -or
        $ciphertext.Length -gt $maxEncryptedPayloadBytes -or
        $tag.Length -ne $tagLength
    ) {
        throw "The updater backup header contains invalid cryptographic fields."
    }

    $key = New-BackupKey -PassphraseBytes $PassphraseBytes -Salt $salt
    $plaintext = [byte[]]::new($ciphertext.Length)
    $aad = Get-BackupAadBytes -KeyId $keyId -CreatedAtUnixMs $createdAtUnixMs
    $aes = [System.Security.Cryptography.AesGcm]::new($key, $tagLength)
    try {
        $aes.Decrypt($nonce, $ciphertext, $tag, $plaintext, $aad)
        return ,$plaintext
    }
    catch {
        Clear-SecretBytes $plaintext
        throw "The updater backup passphrase is incorrect or the encrypted file was modified."
    }
    finally {
        $aes.Dispose()
        Clear-SecretBytes $key
    }
}

function Read-BackupDocument {
    param([Parameter(Mandatory = $true)][string]$Path)

    $item = Get-Item -LiteralPath $Path -ErrorAction Stop
    if (-not $item.PSIsContainer -and $item.Length -gt $maxBackupFileBytes) {
        throw "The updater backup file exceeds the maximum supported size."
    }
    if ($item.PSIsContainer) {
        throw "The updater backup path points to a directory."
    }
    try {
        $text = [System.IO.File]::ReadAllText(
            $Path,
            [System.Text.UTF8Encoding]::new($false, $true)
        )
        return ($text | ConvertFrom-Json -Depth 16)
    }
    catch {
        throw "The updater backup file is not valid UTF-8 JSON."
    }
}

function Write-BackupDocument {
    param(
        [Parameter(Mandatory = $true)][object]$Document,
        [Parameter(Mandatory = $true)][string]$Path
    )

    if (Test-Path -LiteralPath $Path) {
        throw "Refusing to overwrite an existing updater backup: $Path"
    }
    $parent = [System.IO.Path]::GetDirectoryName($Path)
    if (-not [string]::IsNullOrWhiteSpace($parent)) {
        [void][System.IO.Directory]::CreateDirectory($parent)
    }

    $temporary = "$Path.tmp-$([guid]::NewGuid().ToString('N'))"
    try {
        $json = $Document | ConvertTo-Json -Depth 8
        [System.IO.File]::WriteAllText(
            $temporary,
            $json,
            [System.Text.UTF8Encoding]::new($false)
        )
        [System.IO.File]::Move($temporary, $Path, $false)
    }
    finally {
        if (Test-Path -LiteralPath $temporary) {
            Remove-Item -LiteralPath $temporary -Force -ErrorAction SilentlyContinue
        }
    }
}

function Write-RestoredUpdaterMaterial {
    param(
        [Parameter(Mandatory = $true)][string]$Directory,
        [Parameter(Mandatory = $true)][string]$PrivateKeyText,
        [Parameter(Mandatory = $true)][string]$PasswordText,
        [Parameter(Mandatory = $true)][string]$EncodedPublicKey
    )

    $directoryFull = ConvertTo-FullPath $Directory
    $keyOutput = Join-Path $directoryFull "lumen-launcher-updater.key"
    $publicKeyOutput = "$keyOutput.pub"
    $passwordOutput = Join-Path $directoryFull "lumen-launcher-updater.password.dpapi"
    foreach ($path in @($keyOutput, $publicKeyOutput, $passwordOutput)) {
        if (Test-Path -LiteralPath $path) {
            throw "Refusing to overwrite existing restored updater material: $path"
        }
    }

    [void][System.IO.Directory]::CreateDirectory($directoryFull)
    $createdKey = $false
    $createdPublicKey = $false
    $createdPassword = $false
    try {
        [System.IO.File]::WriteAllText(
            $keyOutput,
            $PrivateKeyText,
            [System.Text.UTF8Encoding]::new($false)
        )
        $createdKey = $true
        [System.IO.File]::WriteAllText(
            $publicKeyOutput,
            $EncodedPublicKey,
            [System.Text.UTF8Encoding]::new($false)
        )
        $createdPublicKey = $true
        $passwordBlob = ConvertTo-DpapiPasswordBlob $PasswordText
        [System.IO.File]::WriteAllBytes($passwordOutput, $passwordBlob)
        $createdPassword = $true
        return [pscustomobject]@{
            KeyPath = $keyOutput
            PublicKeyPath = $publicKeyOutput
            PasswordDpapiPath = $passwordOutput
        }
    }
    catch {
        $originalError = $_
        if ($createdPassword) {
            Remove-Item -LiteralPath $passwordOutput -Force -ErrorAction SilentlyContinue
        }
        if ($createdPublicKey) {
            Remove-Item -LiteralPath $publicKeyOutput -Force -ErrorAction SilentlyContinue
        }
        if ($createdKey) {
            Remove-Item -LiteralPath $keyOutput -Force -ErrorAction SilentlyContinue
        }
        $remaining = @()
        foreach ($path in @($keyOutput, $publicKeyOutput, $passwordOutput)) {
            if (Test-Path -LiteralPath $path) {
                $remaining += $path
            }
        }
        if ($remaining.Count -gt 0) {
            throw "Writing restored updater material failed ($($originalError.Exception.Message)), and cleanup could not remove: $($remaining -join ', '). Delete those files immediately."
        }
        throw $originalError
    }
}

function Invoke-UpdaterSigningDrill {
    param(
        [Parameter(Mandatory = $true)][string]$Root,
        [Parameter(Mandatory = $true)][string]$PrivateKeyText,
        [Parameter(Mandatory = $true)][string]$PasswordText,
        [Parameter(Mandatory = $true)][string]$Version
    )

    $pnpm = Resolve-ToolExecutable -Name "pnpm" -BundledRelativePath "bin/fallback/pnpm.cmd"
    $node = Resolve-ToolExecutable -Name "node" -BundledRelativePath "node/bin/node.exe"

    $tempRoot = [System.IO.Path]::GetFullPath([System.IO.Path]::GetTempPath())
    $drillDirectory = Join-Path $tempRoot "lumen-updater-drill-$([guid]::NewGuid().ToString('N'))"
    [void][System.IO.Directory]::CreateDirectory($drillDirectory)
    $payloadPath = Join-Path $drillDirectory "payload.bin"
    $signaturePath = "$payloadPath.sig"
    $environmentNames = @(
        "TAURI_SIGNING_PRIVATE_KEY",
        "TAURI_SIGNING_PRIVATE_KEY_PASSWORD",
        "PATH"
    )
    $previousEnvironment = @{}
    foreach ($name in $environmentNames) {
        $previousEnvironment[$name] = [Environment]::GetEnvironmentVariable($name, "Process")
    }
    $pushed = $false

    try {
        [System.IO.File]::WriteAllText(
            $payloadPath,
            "LUMEN updater recovery drill $([DateTimeOffset]::UtcNow.ToString('O', [System.Globalization.CultureInfo]::InvariantCulture))",
            [System.Text.UTF8Encoding]::new($false)
        )
        [Environment]::SetEnvironmentVariable("TAURI_SIGNING_PRIVATE_KEY", $PrivateKeyText, "Process")
        [Environment]::SetEnvironmentVariable("TAURI_SIGNING_PRIVATE_KEY_PASSWORD", $PasswordText, "Process")
        $pathPrefix = @(
            (Split-Path $node -Parent),
            (Split-Path $pnpm -Parent)
        ) -join [System.IO.Path]::PathSeparator
        $previousPath = $previousEnvironment["PATH"]
        if (-not [string]::IsNullOrWhiteSpace($previousPath)) {
            $pathPrefix = "$pathPrefix$([System.IO.Path]::PathSeparator)$previousPath"
        }
        [Environment]::SetEnvironmentVariable("PATH", $pathPrefix, "Process")

        Push-Location -LiteralPath $Root
        $pushed = $true
        & $pnpm exec tauri signer sign $payloadPath --app-version $Version *> $null
        if ($LASTEXITCODE -ne 0) {
            throw "The restored updater key could not sign the drill payload (exit code $LASTEXITCODE)."
        }

        $verifier = Join-Path $Root "scripts/verify-updater-signature.mjs"
        $verificationOutput = & $node $verifier --file $payloadPath --signature $signaturePath --expected-version $Version 2>&1
        if ($LASTEXITCODE -ne 0) {
            throw "The restored updater signature did not verify against the embedded public key."
        }
        foreach ($line in $verificationOutput) {
            Write-Host ([string]$line)
        }
        Write-Host "Updater signing drill verified version $Version."
    }
    finally {
        if ($pushed) {
            Pop-Location
        }
        foreach ($name in $environmentNames) {
            [Environment]::SetEnvironmentVariable($name, $previousEnvironment[$name], "Process")
        }
        $resolvedDrill = [System.IO.Path]::GetFullPath($drillDirectory)
        $tempPrefix = $tempRoot.TrimEnd(
            [System.IO.Path]::DirectorySeparatorChar,
            [System.IO.Path]::AltDirectorySeparatorChar
        ) + [System.IO.Path]::DirectorySeparatorChar
        if ($resolvedDrill.StartsWith($tempPrefix, [System.StringComparison]::OrdinalIgnoreCase)) {
            Remove-Item -LiteralPath $resolvedDrill -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

function Invoke-Create {
    $root = (Resolve-Path -LiteralPath $ProjectRoot).Path
    $version = Get-PackageVersion $root
    if (-not [string]::IsNullOrWhiteSpace($ExpectedVersion) -and $ExpectedVersion -ne $version) {
        throw "Create uses the current package.json version ($version), not $ExpectedVersion."
    }
    if ([string]::IsNullOrWhiteSpace($BackupPath)) {
        throw "Create requires -BackupPath."
    }
    $backupFull = ConvertTo-FullPath $BackupPath
    if (Test-Path -LiteralPath $backupFull) {
        throw "Refusing to overwrite an existing updater backup: $backupFull"
    }
    if (-not (Test-Path -LiteralPath $KeyPath -PathType Leaf)) {
        throw "The updater private key file was not found: $KeyPath"
    }
    if (-not (Test-Path -LiteralPath $PasswordDpapiPath -PathType Leaf)) {
        throw "The DPAPI updater password file was not found: $PasswordDpapiPath"
    }

    $rootPrefix = $root.TrimEnd(
        [System.IO.Path]::DirectorySeparatorChar,
        [System.IO.Path]::AltDirectorySeparatorChar
    ) + [System.IO.Path]::DirectorySeparatorChar
    if ($backupFull.StartsWith($rootPrefix, [System.StringComparison]::OrdinalIgnoreCase)) {
        Write-Warning "The backup is being written inside the project workspace. Copy it to independent offline media and remove this working copy."
    }

    $keyId = Get-EmbeddedUpdaterKeyId $root
    $keyBytes = $null
    $passwordBytes = $null
    $passphraseBytes = $null
    $payloadBytes = $null
    $decryptedPayload = $null
    $created = $false
    try {
        $keyBytes = [System.IO.File]::ReadAllBytes((ConvertTo-FullPath $KeyPath))
        $passwordBytes = Read-DpapiPasswordUtf8Bytes (ConvertTo-FullPath $PasswordDpapiPath)
        $passphraseBytes = Read-RecoveryPassphraseBytes -Confirm
        $createdAtUnixMs = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
        $payloadBytes = New-BackupPayloadBytes -KeyBytes $keyBytes -PasswordUtf8Bytes $passwordBytes -KeyId $keyId -Version $version
        $document = ConvertTo-EncryptedBackupDocument -PayloadBytes $payloadBytes -PassphraseBytes $passphraseBytes -KeyId $keyId -CreatedAtUnixMs $createdAtUnixMs
        Write-BackupDocument -Document $document -Path $backupFull
        $created = $true

        $roundTripDocument = Read-BackupDocument $backupFull
        $decryptedPayload = ConvertFrom-EncryptedBackupDocument -Document $roundTripDocument -PassphraseBytes $passphraseBytes
        $restored = ConvertFrom-BackupPayloadBytes -PayloadBytes $decryptedPayload -ExpectedKeyId $keyId
        try {
            Invoke-UpdaterSigningDrill -Root $root -PrivateKeyText $restored.KeyText -PasswordText $restored.PasswordText -Version $version
        }
        finally {
            $restored = $null
        }
        Write-Host "Encrypted updater key backup created and verified: $backupFull"
        Write-Host "Key ID: $keyId"
        Write-Host "Created at UTC: $([DateTimeOffset]::FromUnixTimeMilliseconds($createdAtUnixMs).ToString('O', [System.Globalization.CultureInfo]::InvariantCulture))"
    }
    catch {
        $originalError = $_
        if ($created -and (Test-Path -LiteralPath $backupFull)) {
            Remove-Item -LiteralPath $backupFull -Force -ErrorAction SilentlyContinue
        }
        if ($created -and (Test-Path -LiteralPath $backupFull)) {
            throw "Updater backup verification failed ($($originalError.Exception.Message)), and the unverified backup could not be removed: $backupFull. Delete it manually."
        }
        throw $originalError
    }
    finally {
        Clear-SecretBytes $keyBytes
        Clear-SecretBytes $passwordBytes
        Clear-SecretBytes $passphraseBytes
        Clear-SecretBytes $payloadBytes
        Clear-SecretBytes $decryptedPayload
    }
}

function Invoke-Verify {
    $root = (Resolve-Path -LiteralPath $ProjectRoot).Path
    $version = Get-PackageVersion $root
    if (-not [string]::IsNullOrWhiteSpace($ExpectedVersion)) {
        if ($ExpectedVersion -notmatch "^[0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.-]+)?$") {
            throw "ExpectedVersion is not a valid release version: $ExpectedVersion"
        }
        $version = $ExpectedVersion
    }
    if ([string]::IsNullOrWhiteSpace($BackupPath)) {
        throw "Verify requires -BackupPath."
    }
    $backupFull = ConvertTo-FullPath $BackupPath
    if (-not (Test-Path -LiteralPath $backupFull -PathType Leaf)) {
        throw "The updater backup file was not found: $backupFull"
    }

    $keyId = Get-EmbeddedUpdaterKeyId $root
    $document = Read-BackupDocument $backupFull
    $documentKeyId = [string](Get-RequiredPropertyValue $document "keyId" "updater backup")
    if ($documentKeyId -ne $keyId) {
        throw "The backup key ID does not match the updater public key embedded in this repository."
    }

    $passphraseBytes = $null
    $payloadBytes = $null
    try {
        $passphraseBytes = Read-RecoveryPassphraseBytes
        $payloadBytes = ConvertFrom-EncryptedBackupDocument -Document $document -PassphraseBytes $passphraseBytes
        $restored = ConvertFrom-BackupPayloadBytes -PayloadBytes $payloadBytes -ExpectedKeyId $keyId
        try {
            Invoke-UpdaterSigningDrill -Root $root -PrivateKeyText $restored.KeyText -PasswordText $restored.PasswordText -Version $version
        }
        finally {
            $restored = $null
        }
        Write-Host "Updater backup verified successfully: $backupFull"
    }
    finally {
        Clear-SecretBytes $passphraseBytes
        Clear-SecretBytes $payloadBytes
    }
}

function Invoke-Restore {
    $root = (Resolve-Path -LiteralPath $ProjectRoot).Path
    $version = Get-PackageVersion $root
    if (-not [string]::IsNullOrWhiteSpace($ExpectedVersion)) {
        if ($ExpectedVersion -notmatch "^[0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.-]+)?$") {
            throw "ExpectedVersion is not a valid release version: $ExpectedVersion"
        }
        $version = $ExpectedVersion
    }
    if ([string]::IsNullOrWhiteSpace($BackupPath)) {
        throw "Restore requires -BackupPath."
    }
    if ([string]::IsNullOrWhiteSpace($RestoreDirectory)) {
        throw "Restore requires -RestoreDirectory."
    }
    $backupFull = ConvertTo-FullPath $BackupPath
    if (-not (Test-Path -LiteralPath $backupFull -PathType Leaf)) {
        throw "The updater backup file was not found: $backupFull"
    }
    $restoreFull = ConvertTo-FullPath $RestoreDirectory
    $rootPrefix = $root.TrimEnd(
        [System.IO.Path]::DirectorySeparatorChar,
        [System.IO.Path]::AltDirectorySeparatorChar
    ) + [System.IO.Path]::DirectorySeparatorChar
    if ($restoreFull.StartsWith($rootPrefix, [System.StringComparison]::OrdinalIgnoreCase)) {
        Write-Warning "The restored key material is being written inside the project workspace. Use a private, isolated directory and remove it after verification."
    }
    Write-Warning "Restored key files inherit the target directory ACL. Ensure only the intended Windows user can read $restoreFull."

    $publicKey = Get-EmbeddedUpdaterPublicKey $root
    $document = Read-BackupDocument $backupFull
    $documentKeyId = [string](Get-RequiredPropertyValue $document "keyId" "updater backup")
    if ($documentKeyId -ne $publicKey.KeyId) {
        throw "The backup key ID does not match the updater public key embedded in this repository."
    }

    $passphraseBytes = $null
    $payloadBytes = $null
    $restoredFiles = $null
    $restoredPasswordBytes = $null
    try {
        $passphraseBytes = Read-RecoveryPassphraseBytes
        $payloadBytes = ConvertFrom-EncryptedBackupDocument -Document $document -PassphraseBytes $passphraseBytes
        $restored = ConvertFrom-BackupPayloadBytes -PayloadBytes $payloadBytes -ExpectedKeyId $publicKey.KeyId
        try {
            $restoredFiles = Write-RestoredUpdaterMaterial -Directory $restoreFull -PrivateKeyText $restored.KeyText -PasswordText $restored.PasswordText -EncodedPublicKey $publicKey.Encoded
        }
        finally {
            $restored = $null
        }

        $utf8 = [System.Text.UTF8Encoding]::new($false, $true)
        try {
            $restoredKeyText = $utf8.GetString([System.IO.File]::ReadAllBytes($restoredFiles.KeyPath))
            $restoredPasswordBytes = Read-DpapiPasswordUtf8Bytes $restoredFiles.PasswordDpapiPath
        }
        catch {
            throw "The restored updater key or DPAPI password could not be read back."
        }
        try {
            $restoredPasswordText = $utf8.GetString($restoredPasswordBytes)
        }
        finally {
            Clear-SecretBytes $restoredPasswordBytes
        }

        Invoke-UpdaterSigningDrill -Root $root -PrivateKeyText $restoredKeyText -PasswordText $restoredPasswordText -Version $version
        $restoredKeyText = $null
        $restoredPasswordText = $null
        Write-Host "Updater key material restored and verified."
        Write-Host "Private key: $($restoredFiles.KeyPath)"
        Write-Host "Public key: $($restoredFiles.PublicKeyPath)"
        Write-Host "DPAPI password: $($restoredFiles.PasswordDpapiPath)"
    }
    catch {
        $originalError = $_
        if ($null -ne $restoredFiles) {
            foreach ($path in @($restoredFiles.PasswordDpapiPath, $restoredFiles.PublicKeyPath, $restoredFiles.KeyPath)) {
                if (Test-Path -LiteralPath $path) {
                    Remove-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
                }
            }
        }
        if ($null -ne $restoredFiles) {
            $remaining = @()
            foreach ($path in @($restoredFiles.KeyPath, $restoredFiles.PublicKeyPath, $restoredFiles.PasswordDpapiPath)) {
                if (Test-Path -LiteralPath $path) {
                    $remaining += $path
                }
            }
            if ($remaining.Count -gt 0) {
                throw "Restored updater material verification failed ($($originalError.Exception.Message)), and cleanup could not remove: $($remaining -join ', '). Delete those files immediately."
            }
        }
        throw $originalError
    }
    finally {
        Clear-SecretBytes $passphraseBytes
        Clear-SecretBytes $payloadBytes
    }
}

function Invoke-SelfTest {
    $root = (Resolve-Path -LiteralPath $ProjectRoot).Path
    $publicKey = Get-EmbeddedUpdaterPublicKey $root
    $keyId = $publicKey.KeyId
    $resolvedPnpm = Resolve-ToolExecutable -Name "pnpm" -BundledRelativePath "bin/fallback/pnpm.cmd"
    $resolvedNode = Resolve-ToolExecutable -Name "node" -BundledRelativePath "node/bin/node.exe"
    if (-not (Test-Path -LiteralPath $resolvedPnpm -PathType Leaf) -or -not (Test-Path -LiteralPath $resolvedNode -PathType Leaf)) {
        throw "The updater backup tool could not resolve pnpm and Node.js."
    }
    $syntheticKeyText = "untrusted comment: synthetic updater test key`n$([Convert]::ToBase64String([System.Security.Cryptography.RandomNumberGenerator]::GetBytes(32)))"
    $syntheticKeyBytes = [System.Text.UTF8Encoding]::new($false).GetBytes($syntheticKeyText)
    $syntheticPasswordText = "合成测试-$([Convert]::ToHexString([System.Security.Cryptography.RandomNumberGenerator]::GetBytes(12)))"
    $syntheticPasswordBytes = [System.Text.UTF8Encoding]::new($false).GetBytes($syntheticPasswordText)
    $passphraseBytes = [System.Text.UTF8Encoding]::new($false).GetBytes(
        [Convert]::ToBase64String([System.Security.Cryptography.RandomNumberGenerator]::GetBytes(32))
    )
    $wrongPassphraseBytes = [System.Text.UTF8Encoding]::new($false).GetBytes(
        [Convert]::ToBase64String([System.Security.Cryptography.RandomNumberGenerator]::GetBytes(32))
    )
    $payloadBytes = $null
    $decryptedPayload = $null
    $tempBackupPath = Join-Path ([System.IO.Path]::GetTempPath()) "lumen-updater-backup-selftest-$([guid]::NewGuid().ToString('N')).json"
    $tempRestoreDirectory = Join-Path ([System.IO.Path]::GetTempPath()) "lumen-updater-restore-selftest-$([guid]::NewGuid().ToString('N'))"
    try {
        $createdAtUnixMs = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
        $payloadBytes = New-BackupPayloadBytes -KeyBytes $syntheticKeyBytes -PasswordUtf8Bytes $syntheticPasswordBytes -KeyId $keyId -Version "0.0.0-selftest"
        $document = ConvertTo-EncryptedBackupDocument -PayloadBytes $payloadBytes -PassphraseBytes $passphraseBytes -KeyId $keyId -CreatedAtUnixMs $createdAtUnixMs
        Write-BackupDocument -Document $document -Path $tempBackupPath
        $backupOverwriteRejected = $false
        try {
            Write-BackupDocument -Document $document -Path $tempBackupPath
        }
        catch {
            $backupOverwriteRejected = $true
        }
        if (-not $backupOverwriteRejected) {
            throw "The backup tool allowed an existing backup file to be overwritten."
        }
        $documentJson = Get-Content -LiteralPath $tempBackupPath -Raw
        if (
            $documentJson.Contains([Convert]::ToBase64String($syntheticKeyBytes)) -or
            $documentJson.Contains([Convert]::ToBase64String($syntheticPasswordBytes))
        ) {
            throw "The encrypted backup unexpectedly contains plaintext key or password material."
        }

        $roundTripDocument = Read-BackupDocument $tempBackupPath
        $decryptedPayload = ConvertFrom-EncryptedBackupDocument -Document $roundTripDocument -PassphraseBytes $passphraseBytes
        $restored = ConvertFrom-BackupPayloadBytes -PayloadBytes $decryptedPayload -ExpectedKeyId $keyId
        if ($restored.KeyText -ne $syntheticKeyText -or $restored.PasswordText -ne $syntheticPasswordText) {
            throw "The encrypted backup round trip did not preserve the synthetic credentials."
        }

        $wrongPassphraseRejected = $false
        try {
            $rejected = ConvertFrom-EncryptedBackupDocument -Document $roundTripDocument -PassphraseBytes $wrongPassphraseBytes
            Clear-SecretBytes $rejected
        }
        catch {
            $wrongPassphraseRejected = $true
        }
        if (-not $wrongPassphraseRejected) {
            throw "The encrypted backup accepted an incorrect passphrase."
        }

        $tamperedDocument = $documentJson | ConvertFrom-Json -Depth 16
        $tamperedCiphertext = ConvertFrom-StrictBase64 ([string]$tamperedDocument.ciphertext) "self-test ciphertext"
        $tamperedCiphertext[0] = $tamperedCiphertext[0] -bxor 1
        $tamperedDocument.ciphertext = [Convert]::ToBase64String($tamperedCiphertext)
        $tamperRejected = $false
        try {
            $rejected = ConvertFrom-EncryptedBackupDocument -Document $tamperedDocument -PassphraseBytes $passphraseBytes
            Clear-SecretBytes $rejected
        }
        catch {
            $tamperRejected = $true
        }
        if (-not $tamperRejected) {
            throw "The encrypted backup accepted modified ciphertext."
        }

        $restoredFiles = Write-RestoredUpdaterMaterial -Directory $tempRestoreDirectory -PrivateKeyText $syntheticKeyText -PasswordText $syntheticPasswordText -EncodedPublicKey $publicKey.Encoded
        $restoreOverwriteRejected = $false
        try {
            $null = Write-RestoredUpdaterMaterial -Directory $tempRestoreDirectory -PrivateKeyText $syntheticKeyText -PasswordText $syntheticPasswordText -EncodedPublicKey $publicKey.Encoded
        }
        catch {
            $restoreOverwriteRejected = $true
        }
        if (-not $restoreOverwriteRejected) {
            throw "The restore tool allowed existing updater material to be overwritten."
        }
        $utf8 = [System.Text.UTF8Encoding]::new($false, $true)
        $restoredKeyText = $utf8.GetString([System.IO.File]::ReadAllBytes($restoredFiles.KeyPath))
        $restoredPublicKeyText = $utf8.GetString([System.IO.File]::ReadAllBytes($restoredFiles.PublicKeyPath))
        $roundTripPassword = Read-DpapiPasswordUtf8Bytes $restoredFiles.PasswordDpapiPath
        try {
            if ($restoredKeyText -ne $syntheticKeyText -or $restoredPublicKeyText -ne $publicKey.Encoded) {
                throw "The restored updater key files did not round trip."
            }
            if (-not [System.Security.Cryptography.CryptographicOperations]::FixedTimeEquals($roundTripPassword, $syntheticPasswordBytes)) {
                throw "The UTF-16LE DPAPI password conversion self-test failed."
            }
        }
        finally {
            Clear-SecretBytes $roundTripPassword
        }

        Write-Host "Updater backup self-test passed."
    }
    finally {
        Clear-SecretBytes $syntheticKeyBytes
        Clear-SecretBytes $syntheticPasswordBytes
        Clear-SecretBytes $passphraseBytes
        Clear-SecretBytes $wrongPassphraseBytes
        Clear-SecretBytes $payloadBytes
        Clear-SecretBytes $decryptedPayload
        if (Test-Path -LiteralPath $tempBackupPath) {
            Remove-Item -LiteralPath $tempBackupPath -Force -ErrorAction SilentlyContinue
        }
        if (Test-Path -LiteralPath $tempRestoreDirectory) {
            $tempRoot = [System.IO.Path]::GetFullPath([System.IO.Path]::GetTempPath())
            $tempPrefix = $tempRoot.TrimEnd(
                [System.IO.Path]::DirectorySeparatorChar,
                [System.IO.Path]::AltDirectorySeparatorChar
            ) + [System.IO.Path]::DirectorySeparatorChar
            $resolvedRestore = [System.IO.Path]::GetFullPath($tempRestoreDirectory)
            if ($resolvedRestore.StartsWith($tempPrefix, [System.StringComparison]::OrdinalIgnoreCase)) {
                Remove-Item -LiteralPath $resolvedRestore -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
    }
}

if ([string]::IsNullOrWhiteSpace($KeyPath)) {
    $KeyPath = Join-Path ([Environment]::GetFolderPath("UserProfile")) ".tauri/lumen-launcher-updater.key"
}
if ([string]::IsNullOrWhiteSpace($PasswordDpapiPath)) {
    $PasswordDpapiPath = Join-Path ([Environment]::GetFolderPath("UserProfile")) ".tauri/lumen-launcher-updater.password.dpapi"
}

switch ($Command) {
    "Create" { Invoke-Create }
    "Verify" { Invoke-Verify }
    "Restore" { Invoke-Restore }
    "SelfTest" { Invoke-SelfTest }
}
