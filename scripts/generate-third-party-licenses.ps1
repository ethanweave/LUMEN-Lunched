[CmdletBinding()]
param(
    [string]$ProjectRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path,
    [Parameter(Mandatory = $true)]
    [string]$OutputPath
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$root = (Resolve-Path -LiteralPath $ProjectRoot).Path
if (-not [System.IO.Path]::IsPathRooted($OutputPath)) {
    $OutputPath = Join-Path (Get-Location).Path $OutputPath
}
$OutputPath = [System.IO.Path]::GetFullPath($OutputPath)

$packageJson = Get-Content -LiteralPath (Join-Path $root "package.json") -Raw | ConvertFrom-Json
$version = [string]$packageJson.version

$fallbackLicenses = @{
    "alloc-stdlib@0.3.0" = @(
        @{
            Label = "LICENSE (source repository)"
            Path = "licenses/upstream/alloc-stdlib-LICENSE.txt"
            Sha256 = "c0c56f26d9c051cac4d200c34c84e7ae9aaa853e01a982a1df08b09931e518ae"
        }
    )
    "selectors@0.41.0" = @(
        @{
            Label = "MPL-2.0 canonical text"
            Path = "licenses/upstream/MPL-2.0.txt"
            Sha256 = "3f3d9e0024b1921b067d6f7f88deb4a60cbe7a78e76c64e3f1d7fc3b779b9d04"
        }
    )
    "tauri-plugin@2.8.1" = @(
        @{
            Label = "LICENSE-APACHE-2.0 (source repository)"
            Path = "licenses/upstream/tauri-LICENSE-APACHE-2.0.txt"
            Sha256 = "bb28c48e3e078166e91cfc2b6db7ffebb8a0973b9e23b3df060561292d8d69ec"
        }
        @{
            Label = "LICENSE-MIT (source repository)"
            Path = "licenses/upstream/tauri-LICENSE-MIT.txt"
            Sha256 = "9dd42ea92cff2ede5cd477cbfcce051b2d0115c0ac7f368ee88cb545055dff1d"
        }
    )
    "webview2-com@0.39.1" = @(
        @{
            Label = "LICENSE (source repository)"
            Path = "licenses/upstream/webview2-rs-LICENSE.txt"
            Sha256 = "0dcf41516e608bbcb6cdc5229feb7b86fe4a643b85e7df251133c93408fdac73"
        }
    )
    "webview2-com-macros@0.8.1" = @(
        @{
            Label = "LICENSE (source repository)"
            Path = "licenses/upstream/webview2-rs-LICENSE.txt"
            Sha256 = "0dcf41516e608bbcb6cdc5229feb7b86fe4a643b85e7df251133c93408fdac73"
        }
    )
    "webview2-com-sys@0.39.1" = @(
        @{
            Label = "LICENSE (source repository)"
            Path = "licenses/upstream/webview2-rs-LICENSE.txt"
            Sha256 = "0dcf41516e608bbcb6cdc5229feb7b86fe4a643b85e7df251133c93408fdac73"
        }
    )
}

$texts = @{}

function ConvertTo-NormalizedLicenseText {
    param([Parameter(Mandatory = $true)][string]$Text)

    $normalized = $Text.Replace("`r`n", "`n").Replace("`r", "`n")
    $normalized = $normalized.TrimStart([char]0xFEFF).Trim()
    if ([string]::IsNullOrWhiteSpace($normalized)) {
        throw "License text is empty."
    }
    return $normalized + "`n"
}

function Add-LicenseText {
    param(
        [Parameter(Mandatory = $true)][hashtable]$TextTable,
        [Parameter(Mandatory = $true)][string]$Text,
        [Parameter(Mandatory = $true)][string]$PackageLabel,
        [Parameter(Mandatory = $true)][string]$FileName
    )

    $normalized = ConvertTo-NormalizedLicenseText -Text $Text
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($normalized)
    $sha256 = [System.Security.Cryptography.SHA256]::Create()
    try {
        $hash = [System.Convert]::ToHexString($sha256.ComputeHash($bytes)).ToLowerInvariant()
    }
    finally {
        $sha256.Dispose()
    }

    if (-not $TextTable.ContainsKey($hash)) {
        $TextTable[$hash] = @{
            Text = $normalized
            Packages = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
            Files = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
        }
    }
    [void]$TextTable[$hash].Packages.Add($PackageLabel)
    [void]$TextTable[$hash].Files.Add($FileName)
    return $hash
}

function Get-LicenseFiles {
    param(
        [Parameter(Mandatory = $true)][string]$Directory,
        [string]$DeclaredFile
    )

    $files = [System.Collections.Generic.List[System.IO.FileInfo]]::new()
    $seenPaths = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
    if (Test-Path -LiteralPath $Directory -PathType Container) {
        foreach ($file in Get-ChildItem -LiteralPath $Directory -File) {
            if ($file.Name -match "^(?i)(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE)") {
                if ($seenPaths.Add($file.FullName)) {
                    $files.Add($file)
                }
            }
        }
    }
    if (-not [string]::IsNullOrWhiteSpace($DeclaredFile)) {
        $declaredPath = Join-Path $Directory $DeclaredFile
        if (Test-Path -LiteralPath $declaredPath -PathType Leaf) {
            $resolved = (Resolve-Path -LiteralPath $declaredPath).Path
            if ($seenPaths.Add($resolved)) {
                $files.Add((Get-Item -LiteralPath $resolved))
            }
        }
    }
    return @($files | Sort-Object Name)
}

function Get-NormalizedLicenseHash {
    param([Parameter(Mandatory = $true)][string]$Text)

    $normalized = ConvertTo-NormalizedLicenseText -Text $Text
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($normalized)
    $sha256 = [System.Security.Cryptography.SHA256]::Create()
    try {
        return [System.Convert]::ToHexString($sha256.ComputeHash($bytes)).ToLowerInvariant()
    }
    finally {
        $sha256.Dispose()
    }
}

function Get-BundledLicense {
    param(
        [Parameter(Mandatory = $true)][string]$ProjectRoot,
        [Parameter(Mandatory = $true)][string]$RelativePath,
        [Parameter(Mandatory = $true)][string]$ExpectedSha256
    )

    $path = [System.IO.Path]::GetFullPath((Join-Path $ProjectRoot $RelativePath))
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "Bundled license file is missing: $RelativePath"
    }
    $text = [System.IO.File]::ReadAllText($path, [System.Text.Encoding]::UTF8)
    if ([string]::IsNullOrWhiteSpace($text)) {
        throw "Bundled license text is empty: $RelativePath"
    }
    $actualSha256 = Get-NormalizedLicenseHash -Text $text
    if ($actualSha256 -ne $ExpectedSha256) {
        throw "Bundled license text hash mismatch for $RelativePath (expected $ExpectedSha256, got $actualSha256)."
    }
    return $text
}

$metadataLines = & cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc --manifest-path (Join-Path $root "src-tauri/Cargo.toml")
if ($LASTEXITCODE -ne 0) {
    throw "cargo metadata failed with exit code $LASTEXITCODE."
}
$metadata = ($metadataLines -join "`n") | ConvertFrom-Json
$rustPackages = @(
    $metadata.packages |
        Where-Object { $_.source -and $_.source -notlike "path+*" } |
        Sort-Object name, version
)

$indexLines = [System.Collections.Generic.List[string]]::new()
$rustCount = 0
foreach ($package in $rustPackages) {
    $label = "$($package.name) $($package.version)"
    $manifestDirectory = Split-Path -Parent ([string]$package.manifest_path)
    $licenseFiles = @(Get-LicenseFiles -Directory $manifestDirectory -DeclaredFile ([string]$package.license_file))
    $entries = [System.Collections.Generic.List[hashtable]]::new()
    if ($licenseFiles.Count -gt 0) {
        foreach ($file in $licenseFiles) {
            $entries.Add(@{
                FileName = $file.Name
                Text = [System.IO.File]::ReadAllText($file.FullName, [System.Text.Encoding]::UTF8)
            })
        }
    }
    else {
        $key = "$($package.name)@$($package.version)"
        if (-not $fallbackLicenses.ContainsKey($key)) {
            throw "No bundled license file for $label ($key), and no pinned source-repository fallback is configured."
        }
        foreach ($fallback in $fallbackLicenses[$key]) {
            $entries.Add(@{
                FileName = [string]$fallback.Label
                Text = Get-BundledLicense -ProjectRoot $root -RelativePath ([string]$fallback.Path) -ExpectedSha256 ([string]$fallback.Sha256)
            })
        }
    }

    $hashIds = [System.Collections.Generic.List[string]]::new()
    $fileNames = [System.Collections.Generic.List[string]]::new()
    foreach ($entry in $entries) {
        $hash = Add-LicenseText -TextTable $texts -Text ([string]$entry.Text) -PackageLabel "[Rust] $label" -FileName ([string]$entry.FileName)
        $hashIds.Add($hash)
        $fileNames.Add([string]$entry.FileName)
    }
    $sourceUrl = if (-not [string]::IsNullOrWhiteSpace([string]$package.repository)) {
        [string]$package.repository
    }
    else {
        "https://crates.io/crates/$($package.name)/$($package.version)"
    }
    $indexLines.Add("[Rust] $label | License: $($package.license) | Source: $sourceUrl")
    $indexLines.Add("  License text IDs: $($hashIds -join ', '); files: $($fileNames -join ', ')")
    $rustCount += 1
}

$npmPackages = @{}
Push-Location -LiteralPath $root
try {
    $prodLines = & pnpm list --prod --json --depth Infinity
    if ($LASTEXITCODE -ne 0) {
        throw "pnpm list --prod failed with exit code $LASTEXITCODE."
    }
    $prodTree = ($prodLines -join "`n") | ConvertFrom-Json

    function Add-NpmDependencyTree {
        param([Parameter(Mandatory = $true)]$Node)

        foreach ($fieldName in @("dependencies", "optionalDependencies")) {
            $field = $Node.PSObject.Properties[$fieldName]
            if ($null -eq $field -or $null -eq $field.Value) {
                continue
            }
            foreach ($property in $field.Value.PSObject.Properties) {
                $dependency = $property.Value
                if ($null -eq $dependency.path -or $null -eq $dependency.version) {
                    continue
                }
                $key = "$($property.Name)@$($dependency.version)"
                if (-not $npmPackages.ContainsKey($key)) {
                    $npmPackages[$key] = @{
                        Name = [string]$property.Name
                        Version = [string]$dependency.version
                        Path = [string]$dependency.path
                        Resolved = [string]$dependency.resolved
                    }
                }
                Add-NpmDependencyTree -Node $dependency
            }
        }
    }

    $prodRoot = @($prodTree)[0]
    Add-NpmDependencyTree -Node $prodRoot

    $directLines = & pnpm list --json --depth 0
    if ($LASTEXITCODE -ne 0) {
        throw "pnpm list failed with exit code $LASTEXITCODE."
    }
    $directTree = ($directLines -join "`n") | ConvertFrom-Json
    $directRoot = @($directTree)[0]
    $devField = $directRoot.PSObject.Properties["devDependencies"]
    if ($null -ne $devField -and $null -ne $devField.Value) {
        $tailwindField = $devField.Value.PSObject.Properties["tailwindcss"]
        if ($null -ne $tailwindField -and $tailwindField.Value.path) {
            $tailwind = $tailwindField.Value
            $key = "tailwindcss@$($tailwind.version)"
            if (-not $npmPackages.ContainsKey($key)) {
                $npmPackages[$key] = @{
                    Name = "tailwindcss"
                    Version = [string]$tailwind.version
                    Path = [string]$tailwind.path
                    Resolved = [string]$tailwind.resolved
                }
            }
        }
    }
}
finally {
    Pop-Location
}

$npmCount = 0
foreach ($package in ($npmPackages.Values | Sort-Object Name, Version)) {
    $label = "$($package.Name) $($package.Version)"
    $packageManifest = Get-Content -LiteralPath (Join-Path $package.Path "package.json") -Raw | ConvertFrom-Json
    $licenseFiles = @(Get-LicenseFiles -Directory $package.Path -DeclaredFile "")
    if ($licenseFiles.Count -eq 0) {
        throw "No license file found for [NPM] $label at $($package.Path)."
    }
    $hashIds = [System.Collections.Generic.List[string]]::new()
    $fileNames = [System.Collections.Generic.List[string]]::new()
    foreach ($file in $licenseFiles) {
        $text = [System.IO.File]::ReadAllText($file.FullName, [System.Text.Encoding]::UTF8)
        $hash = Add-LicenseText -TextTable $texts -Text $text -PackageLabel "[NPM] $label" -FileName $file.Name
        $hashIds.Add($hash)
        $fileNames.Add($file.Name)
    }
    $licenseExpression = if ($null -ne $packageManifest.license) {
        [string]$packageManifest.license
    }
    else {
        "(see package.json)"
    }
    $sourceUrl = if (-not [string]::IsNullOrWhiteSpace($package.Resolved)) {
        $package.Resolved
    }
    else {
        "https://registry.npmjs.org/$($package.Name)/-/$($package.Name)-$($package.Version).tgz"
    }
    $indexLines.Add("[NPM] $label | License: $licenseExpression | Source: $sourceUrl")
    $indexLines.Add("  License text IDs: $($hashIds -join ', '); files: $($fileNames -join ', ')")
    $npmCount += 1
}

$builder = [System.Text.StringBuilder]::new()
[void]$builder.AppendLine("LUMEN Launcher $version - Third-Party License Texts")
[void]$builder.AppendLine("=" * 79)
[void]$builder.AppendLine("")
[void]$builder.AppendLine("This file reproduces license texts supplied with the locked Rust and frontend packages used to build LUMEN Launcher $version for Windows x86_64. License texts are deduplicated only when their normalized text is byte-for-byte equivalent.")
[void]$builder.AppendLine("")

$mplPackages = @($rustPackages | Where-Object { ([string]$_.license) -match "(^|\W)MPL-2\.0(\W|$)" })
if ($mplPackages.Count -gt 0) {
    [void]$builder.AppendLine("MPL-2.0 SOURCE CODE AVAILABILITY")
    [void]$builder.AppendLine("The following locked Rust packages are made available under the Mozilla Public License 2.0. Corresponding Source Code Form for each exact version is available from its crates.io source archive:")
    foreach ($package in $mplPackages) {
        [void]$builder.AppendLine("  - $($package.name) $($package.version): https://crates.io/api/v1/crates/$($package.name)/$($package.version)/download")
    }
    [void]$builder.AppendLine("")
}

[void]$builder.AppendLine("PACKAGE INDEX")
[void]$builder.AppendLine("=" * 26)
[void]$builder.AppendLine("")
foreach ($line in $indexLines) {
    [void]$builder.AppendLine($line)
}
[void]$builder.AppendLine("")

foreach ($hash in ($texts.Keys | Sort-Object)) {
    $entry = $texts[$hash]
    $usedBy = @($entry.Packages | Sort-Object)
    $sourceFiles = @($entry.Files | Sort-Object)
    [void]$builder.AppendLine("=== TEXT $hash ===")
    [void]$builder.AppendLine("Used by: $($usedBy -join ', ')")
    [void]$builder.AppendLine("Source file names: $($sourceFiles -join ', ')")
    [void]$builder.AppendLine("--- BEGIN LICENSE TEXT ---")
    [void]$builder.Append($entry.Text)
    [void]$builder.AppendLine("--- END LICENSE TEXT ---")
    [void]$builder.AppendLine("")
}

$outputDirectory = Split-Path -Parent $OutputPath
if (-not [string]::IsNullOrWhiteSpace($outputDirectory)) {
    [void][System.IO.Directory]::CreateDirectory($outputDirectory)
}
[System.IO.File]::WriteAllText($OutputPath, $builder.ToString(), [System.Text.UTF8Encoding]::new($false))
Write-Host "Generated third-party license corpus: $rustCount Rust packages, $npmCount npm packages, $($texts.Count) unique license texts."
