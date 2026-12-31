[CmdletBinding()]
param(
    [string]$ProjectRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path,
    [switch]$SkipValidation,
    [switch]$AllowDirty,
    [switch]$IncludeInstaller,
    [string]$UpdateNotes = [Environment]::GetEnvironmentVariable("LUMEN_UPDATE_NOTES"),
    [switch]$DryRun
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$root = (Resolve-Path -LiteralPath $ProjectRoot).Path
$packageJson = Get-Content -LiteralPath (Join-Path $root "package.json") -Raw | ConvertFrom-Json
$version = [string]$packageJson.version
if ($version -notmatch "^[0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.-]+)?$") {
    throw "package.json version is not a valid release version: $version"
}

function Assert-PathWithin {
    param(
        [Parameter(Mandatory = $true)][string]$Candidate,
        [Parameter(Mandatory = $true)][string]$Parent,
        [Parameter(Mandatory = $true)][string]$Label
    )

    $parentFull = [System.IO.Path]::GetFullPath($Parent)
    $separator = [string][System.IO.Path]::DirectorySeparatorChar
    if (-not $parentFull.EndsWith($separator, [System.StringComparison]::Ordinal)) {
        $parentFull += $separator
    }
    $candidateFull = [System.IO.Path]::GetFullPath($Candidate)
    if (-not $candidateFull.StartsWith($parentFull, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "$Label path escaped its allowed directory: $candidateFull"
    }
}

function Sign-UpdaterArtifact {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][string]$Version
    )

    $privateKey = [Environment]::GetEnvironmentVariable("TAURI_SIGNING_PRIVATE_KEY")
    if ([string]::IsNullOrWhiteSpace($privateKey)) {
        throw "TAURI_SIGNING_PRIVATE_KEY is required to sign updater artifacts."
    }

    $privateKeyPath = $null
    if (-not $privateKey.Contains("`n") -and -not $privateKey.Contains("`r")) {
        try {
            if (Test-Path -LiteralPath $privateKey -PathType Leaf -ErrorAction Stop) {
                $privateKeyPath = (Resolve-Path -LiteralPath $privateKey).Path
            }
        }
        catch {
            $privateKeyPath = $null
        }
    }

    if ($null -ne $privateKeyPath) {
        $privateKeyContent = [System.IO.File]::ReadAllText($privateKeyPath)
        try {
            $env:TAURI_SIGNING_PRIVATE_KEY = $privateKeyContent
            & pnpm exec tauri signer sign --app-version $Version $Path
        }
        finally {
            $env:TAURI_SIGNING_PRIVATE_KEY = $privateKey
        }
    }
    else {
        & pnpm exec tauri signer sign --app-version $Version $Path
    }
    if ($LASTEXITCODE -ne 0) {
        throw "Tauri updater signing failed with exit code $LASTEXITCODE for $Path."
    }
}

$tauriConfig = Get-Content -LiteralPath (Join-Path $root "src-tauri/tauri.conf.json") -Raw | ConvertFrom-Json
if ([string]$tauriConfig.version -ne $version) {
    throw "Version mismatch: package.json=$version, tauri.conf.json=$($tauriConfig.version)."
}
$cargoToml = Get-Content -LiteralPath (Join-Path $root "src-tauri/Cargo.toml") -Raw
$cargoVersionMatch = [regex]::Match($cargoToml, '(?m)^version\s*=\s*"([^"]+)"')
if (-not $cargoVersionMatch.Success -or $cargoVersionMatch.Groups[1].Value -ne $version) {
    throw "Version mismatch between package.json and src-tauri/Cargo.toml."
}

$clientId = [Environment]::GetEnvironmentVariable("LUMEN_MICROSOFT_CLIENT_ID")
if ([string]::IsNullOrWhiteSpace($clientId) -or $clientId -notmatch "^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$") {
    throw "LUMEN_MICROSOFT_CLIENT_ID must be set to LUMEN's public Microsoft application ID before building a release."
}
if ($IncludeInstaller) {
    $updaterPrivateKey = [Environment]::GetEnvironmentVariable("TAURI_SIGNING_PRIVATE_KEY")
    if ([string]::IsNullOrWhiteSpace($updaterPrivateKey)) {
        throw "TAURI_SIGNING_PRIVATE_KEY must be set before building an installer-enabled update release."
    }
}

$workRoot = Join-Path $root "work"
$outputsRoot = Join-Path $root "outputs"
$releaseName = "LUMEN-Launcher-$version-Windows-x64"
$portableDirectory = Join-Path $outputsRoot $releaseName
$archivePath = Join-Path $outputsRoot "$releaseName.zip"
$checksumPath = Join-Path $outputsRoot "SHA256SUMS-$version.txt"
$installerName = "LUMEN-Launcher-$version-Windows-x64-Setup.exe"
$installerPath = Join-Path $outputsRoot $installerName
$installerSignatureName = "$installerName.sig"
$installerSignaturePath = Join-Path $outputsRoot $installerSignatureName
$updateManifestName = "latest-$version.json"
$updateManifestPath = Join-Path $outputsRoot $updateManifestName
$stagingRoot = $null
$releasePublished = $false
$publishedPaths = [System.Collections.Generic.List[string]]::new()

Push-Location -LiteralPath $root
try {
    if (-not $AllowDirty) {
        $dirty = & git status --porcelain
        if ($LASTEXITCODE -ne 0) {
            throw "Unable to inspect git status."
        }
        if (@($dirty).Count -gt 0) {
            throw "Working tree is not clean. Commit or stash changes, or use -AllowDirty for a local-only build."
        }
    }

    $releaseOutputs = @($portableDirectory, $archivePath, $checksumPath)
    if ($IncludeInstaller) {
        $releaseOutputs += $installerPath
        $releaseOutputs += $installerSignaturePath
        $releaseOutputs += $updateManifestPath
    }
    $conflicts = @(
        $releaseOutputs |
            Where-Object { Test-Path -LiteralPath $_ }
    )

    if ($DryRun) {
        if ($conflicts.Count -gt 0) {
            Write-Warning "A real build would refuse to overwrite existing artifacts: $($conflicts -join ', ')"
        }
        else {
            Write-Host "Dry run validated version $version, release inputs, and available output paths."
        }
        Write-Host "Planned output: $portableDirectory"
        if ($IncludeInstaller) {
            Write-Host "Planned installer: $installerPath"
            Write-Host "Planned update manifest: $updateManifestPath"
        }
        Write-Host "Windows Authenticode signing: disabled by release policy; Tauri updater signatures remain mandatory."
        return
    }

    if ($conflicts.Count -gt 0) {
        throw "Refusing to overwrite existing release artifact: $($conflicts -join ', ')"
    }

    Write-Host "Windows Authenticode signing is intentionally not applied; Tauri updater signatures remain mandatory."

    if (-not $SkipValidation) {
        $validationCommands = @(
            @("pnpm", @("install", "--frozen-lockfile")),
            @("pnpm", @("test")),
            @("pnpm", @("exec", "tsc", "--noEmit")),
            @("pnpm", @("exec", "vite", "build")),
            @("cargo", @("fmt", "--manifest-path", "src-tauri\Cargo.toml", "--check")),
            @("cargo", @("clippy", "--manifest-path", "src-tauri\Cargo.toml", "--all-targets", "--", "-D", "warnings")),
            @("cargo", @("test", "--manifest-path", "src-tauri\Cargo.toml", "--all-targets")),
            @("git", @("diff", "--check"))
        )
        foreach ($item in $validationCommands) {
            $command = $item[0]
            $arguments = $item[1]
            & $command @arguments
            if ($LASTEXITCODE -ne 0) {
                throw "Validation command failed with exit code $LASTEXITCODE`: $command $($arguments -join ' ')"
            }
        }
    }

    & pnpm exec tauri build --no-bundle --ci
    if ($LASTEXITCODE -ne 0) {
        throw "Tauri release build failed with exit code $LASTEXITCODE."
    }

    $releaseExecutable = Join-Path $root "src-tauri/target/release/lumen-launcher.exe"
    $webViewLoader = Join-Path $root "src-tauri/target/release/WebView2Loader.dll"
    if (-not (Test-Path -LiteralPath $releaseExecutable -PathType Leaf)) {
        throw "Release executable not found: $releaseExecutable"
    }
    if (-not (Test-Path -LiteralPath $webViewLoader -PathType Leaf)) {
        throw "WebView2Loader.dll not found next to the release executable: $webViewLoader"
    }
    $fileVersion = (Get-Item -LiteralPath $releaseExecutable).VersionInfo.FileVersion
    if (-not [string]::IsNullOrWhiteSpace($fileVersion) -and $fileVersion -notlike "$version*") {
        throw "Built executable version $fileVersion does not match release version $version."
    }

    $builtInstaller = $null
    $builtInstallerSignature = $null
    if ($IncludeInstaller) {
        & pnpm exec tauri bundle --bundles nsis --ci --no-binary-patching
        if ($LASTEXITCODE -ne 0) {
            throw "Tauri NSIS bundle failed with exit code $LASTEXITCODE."
        }
        $builtInstaller = Join-Path $root "src-tauri/target/release/bundle/nsis/Lumen Launcher_${version}_x64-setup.exe"
        if (-not (Test-Path -LiteralPath $builtInstaller -PathType Leaf)) {
            throw "NSIS setup executable not found: $builtInstaller"
        }
        $builtInstallerSignature = "$builtInstaller.sig"
        if (Test-Path -LiteralPath $builtInstallerSignature -PathType Leaf) {
            Remove-Item -LiteralPath $builtInstallerSignature -Force
        }
        Sign-UpdaterArtifact -Path $builtInstaller -Version $version
        if (-not (Test-Path -LiteralPath $builtInstallerSignature -PathType Leaf)) {
            throw "Updater signature not found after signing: $builtInstallerSignature"
        }
        $updaterSignature = (Get-Content -LiteralPath $builtInstallerSignature -Raw).Trim()
        if ([string]::IsNullOrWhiteSpace($updaterSignature)) {
            throw "Updater signature is empty: $builtInstallerSignature"
        }
    }

    [void][System.IO.Directory]::CreateDirectory($workRoot)
    $stagingRoot = Join-Path $workRoot "release-staging-$version-$([Guid]::NewGuid().ToString('N'))"
    Assert-PathWithin -Candidate $stagingRoot -Parent $workRoot -Label "Release staging directory"
    $stagedPortableDirectory = Join-Path $stagingRoot $releaseName
    $stagedArchivePath = Join-Path $stagingRoot "$releaseName.zip"
    $stagedChecksumPath = Join-Path $stagingRoot "SHA256SUMS-$version.txt"
    $stagedInstallerPath = Join-Path $stagingRoot $installerName
    $stagedInstallerSignaturePath = Join-Path $stagingRoot $installerSignatureName
    $stagedUpdateManifestPath = Join-Path $stagingRoot $updateManifestName

    [void][System.IO.Directory]::CreateDirectory($stagedPortableDirectory)
    [void][System.IO.Directory]::CreateDirectory((Join-Path $stagedPortableDirectory "licenses"))
    Copy-Item -LiteralPath $releaseExecutable -Destination (Join-Path $stagedPortableDirectory "lumen-launcher.exe")
    Copy-Item -LiteralPath $webViewLoader -Destination (Join-Path $stagedPortableDirectory "WebView2Loader.dll")
    Copy-Item -LiteralPath (Join-Path $root "README.md") -Destination (Join-Path $stagedPortableDirectory "README.txt")
    Copy-Item -LiteralPath (Join-Path $root "THIRD_PARTY_NOTICES.md") -Destination (Join-Path $stagedPortableDirectory "THIRD_PARTY_NOTICES.md")
    Copy-Item -LiteralPath (Join-Path $root "licenses/Lucide-ISC.txt") -Destination (Join-Path $stagedPortableDirectory "licenses/Lucide-ISC.txt")
    Copy-Item -LiteralPath (Join-Path $root "licenses/Microsoft-WebView2-LICENSE.txt") -Destination (Join-Path $stagedPortableDirectory "licenses/Microsoft-WebView2-LICENSE.txt")
    if ($IncludeInstaller) {
        Copy-Item -LiteralPath $builtInstaller -Destination $stagedInstallerPath
        Copy-Item -LiteralPath $builtInstallerSignature -Destination $stagedInstallerSignaturePath
    }

    & (Join-Path $PSScriptRoot "generate-third-party-licenses.ps1") -ProjectRoot $root -OutputPath (Join-Path $stagedPortableDirectory "licenses/THIRD-PARTY-LICENSES.txt")
    if ($LASTEXITCODE -ne 0 -and $null -ne $LASTEXITCODE) {
        throw "Third-party license generation failed."
    }

    $updateManifestHash = $null
    if ($IncludeInstaller) {
        $repositoryUrl = [string]$packageJson.repository.url
        if ($repositoryUrl -notmatch "^https://github\.com/[^/]+/[^/]+(?:\.git)?$") {
            throw "package.json repository.url must point to a GitHub repository before generating latest.json."
        }
        $repositoryUrl = $repositoryUrl -replace "\.git$", ""
        $notes = $UpdateNotes
        if ([string]::IsNullOrWhiteSpace($notes)) {
            $notes = "LUMEN Launcher $version 已发布，请查看 GitHub Release 了解完整变更。"
        }
        $installerUrl = "$repositoryUrl/releases/download/v$version/$installerName"
        $updateManifest = [ordered]@{
            version = $version
            notes = $notes
            pub_date = [DateTime]::UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'")
            platforms = [ordered]@{
                "windows-x86_64" = [ordered]@{
                    signature = $updaterSignature
                    url = $installerUrl
                }
            }
        }
        $updateManifestText = ($updateManifest | ConvertTo-Json -Depth 5) + "`n"
        $validatedUpdateManifest = $updateManifestText | ConvertFrom-Json
        $windowsRelease = $validatedUpdateManifest.platforms."windows-x86_64"
        if (
            [string]$validatedUpdateManifest.version -ne $version -or
            [string]$windowsRelease.signature -ne $updaterSignature -or
            [string]$windowsRelease.url -ne $installerUrl
        ) {
            throw "Generated latest.json failed its release metadata validation."
        }
        [System.IO.File]::WriteAllText(
            $stagedUpdateManifestPath,
            $updateManifestText,
            [System.Text.UTF8Encoding]::new($false)
        )
    }

    Compress-Archive -Path (Join-Path $stagedPortableDirectory "*") -DestinationPath $stagedArchivePath -CompressionLevel Optimal
    $archiveHash = (Get-FileHash -LiteralPath $stagedArchivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    $checksumLines = [System.Collections.Generic.List[string]]::new()
    $checksumLines.Add("$archiveHash  $releaseName.zip")
    if ($IncludeInstaller) {
        $installerHash = (Get-FileHash -LiteralPath $stagedInstallerPath -Algorithm SHA256).Hash.ToLowerInvariant()
        $checksumLines.Add("$installerHash  $installerName")
    }
    if ($IncludeInstaller) {
        $updateManifestHash = (Get-FileHash -LiteralPath $stagedUpdateManifestPath -Algorithm SHA256).Hash.ToLowerInvariant()
        $checksumLines.Add("$updateManifestHash  latest.json")
    }
    [System.IO.File]::WriteAllText(
        $stagedChecksumPath,
        (($checksumLines -join "`n") + "`n"),
        [System.Text.UTF8Encoding]::new($false)
    )

    [void][System.IO.Directory]::CreateDirectory($outputsRoot)
    $finalPaths = @($portableDirectory, $archivePath, $checksumPath)
    if ($IncludeInstaller) {
        $finalPaths += $installerPath
        $finalPaths += $installerSignaturePath
        $finalPaths += $updateManifestPath
    }
    foreach ($path in $finalPaths) {
        if (Test-Path -LiteralPath $path) {
            throw "Refusing to overwrite release artifact created during the build: $path"
        }
        Assert-PathWithin -Candidate $path -Parent $outputsRoot -Label "Release output"
    }

    Move-Item -LiteralPath $stagedPortableDirectory -Destination $portableDirectory
    $publishedPaths.Add($portableDirectory)
    Move-Item -LiteralPath $stagedArchivePath -Destination $archivePath
    $publishedPaths.Add($archivePath)
    Move-Item -LiteralPath $stagedChecksumPath -Destination $checksumPath
    $publishedPaths.Add($checksumPath)
    if ($IncludeInstaller) {
        Move-Item -LiteralPath $stagedInstallerPath -Destination $installerPath
        $publishedPaths.Add($installerPath)
        Move-Item -LiteralPath $stagedInstallerSignaturePath -Destination $installerSignaturePath
        $publishedPaths.Add($installerSignaturePath)
        Move-Item -LiteralPath $stagedUpdateManifestPath -Destination $updateManifestPath
        $publishedPaths.Add($updateManifestPath)
    }
    Write-Host "Release artifacts written without overwriting existing versions:"
    Write-Host "  $archivePath"
    Write-Host "  $checksumPath"
    if ($IncludeInstaller) {
        Write-Host "  $installerPath"
        Write-Host "  $installerSignaturePath"
        Write-Host "  $updateManifestPath"
    }
    Write-Host "  EXE SHA-256: $((Get-FileHash -LiteralPath $releaseExecutable -Algorithm SHA256).Hash.ToLowerInvariant())"
    Write-Host "  ZIP SHA-256: $archiveHash"
    if ($IncludeInstaller) {
        Write-Host "  Installer SHA-256: $installerHash"
        Write-Host "  Update manifest SHA-256: $updateManifestHash"
    }
    $signature = Get-AuthenticodeSignature -LiteralPath (Join-Path $portableDirectory "lumen-launcher.exe")
    Write-Host "  Authenticode (not applied by this release flow): $($signature.Status)"
    if ($signature.Status -ne "NotSigned") {
        Write-Warning "This release flow did not apply Authenticode, but the executable reports $($signature.Status)."
    }
    if ($IncludeInstaller) {
        $installerSignature = Get-AuthenticodeSignature -LiteralPath $installerPath
        Write-Host "  Installer Authenticode (not applied by this release flow): $($installerSignature.Status)"
        if ($installerSignature.Status -ne "NotSigned") {
            Write-Warning "This release flow did not apply Authenticode, but the installer reports $($installerSignature.Status)."
        }
    }
    $releasePublished = $true
}
finally {
    if (-not $releasePublished -and $publishedPaths.Count -gt 0) {
        for ($index = $publishedPaths.Count - 1; $index -ge 0; $index--) {
            $publishedPath = $publishedPaths[$index]
            try {
                Assert-PathWithin -Candidate $publishedPath -Parent $outputsRoot -Label "Release rollback"
                if (Test-Path -LiteralPath $publishedPath) {
                    Remove-Item -LiteralPath $publishedPath -Recurse -Force
                }
            }
            catch {
                Write-Warning "Unable to roll back partial release output $publishedPath`: $($_.Exception.Message)"
            }
        }
    }
    if (-not [string]::IsNullOrWhiteSpace($stagingRoot) -and (Test-Path -LiteralPath $stagingRoot)) {
        try {
            Assert-PathWithin -Candidate $stagingRoot -Parent $workRoot -Label "Release staging cleanup"
            Remove-Item -LiteralPath $stagingRoot -Recurse -Force
        }
        catch {
            Write-Warning "Unable to clean release staging directory $stagingRoot`: $($_.Exception.Message)"
        }
    }
    Pop-Location
}
