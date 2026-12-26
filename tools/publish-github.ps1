<#
    Publish Rillune to its public GitHub repository, and optionally a release.

    The public repository does not carry this checkout's history: the working
    history holds test logs with local paths and machine details. Each publish
    instead adds one commit on top of the public `main`, whose files are this
    checkout's HEAD minus the paths listed in $Private. The local branches and
    history are not touched.

    With -Release it also tags that commit v<version> (the version in Cargo.toml),
    creates the GitHub release, uploads the installer built by
    tools\package-windows.ps1 (and the phone app, when there is one) with their SHA-256,
    and signs the release with tools\sign-release.ps1: installed copies of Rillune install
    an update only when its package is in the release's signed list. The Linux and Mac
    packages come from GitHub's Release workflow afterwards; once it has finished, run
    tools\sign-release.ps1 again so that they are in the list too.

    .\tools\publish-github.ps1 [-Release] [-Notes "What changed"] [-Message "..."]
#>
param(
    [switch]$Release,
    [string]$Notes = '',
    [string]$Message = '',
    [string]$Repo = 'Apisalam/rillune'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
# Never published: test logs and screenshots of a real library, Riff's own source kept
# for reference, and the papers written for TIDAL's reviewers.
$Private = @('crates/rillune-plugins/providers/*.rs', 'evidence', 'docs/tidal', 'reference/riff-src', 'home_ref.png')

function Invoke-Git {
    # Git writes progress to stderr; only its exit code says whether it worked.
    $ErrorActionPreference = 'Continue'
    $output = & git @args
    if ($LASTEXITCODE -ne 0) { throw "git $($args -join ' ') failed" }
    $output
}

Push-Location $root
$index = Join-Path ([IO.Path]::GetTempPath()) "rillune-publish-$PID.index"
try {
    if (Invoke-Git status --porcelain --untracked-files=no) {
        throw 'Commit or stash your changes first: only committed work is published.'
    }
    # The same checks CI makes, before anyone else can see the result.
    $ErrorActionPreference = 'Continue'
    $log = Join-Path ([IO.Path]::GetTempPath()) "rillune-publish-$PID.log"
    $report = Join-Path ([IO.Path]::GetTempPath()) "rillune-publish-$PID.json"
    & cmd /c "cargo test --workspace --release --locked > `"$log`" 2>&1"
    if ($LASTEXITCODE -ne 0) { throw "Not published: the tests do not pass. See $log" }
    foreach ($audit in '--verify-settings', '--verify-theme') {
        & cmd /c "cargo run --release --locked -- $audit `"$report`" >> `"$log`" 2>&1"
        if ($LASTEXITCODE -ne 0) { throw "Not published: $audit does not pass. See $log" }
    }
    Remove-Item -LiteralPath $log, $report -ErrorAction SilentlyContinue
    $ErrorActionPreference = 'Stop'

    $version = (Select-String -Path 'Cargo.toml' -Pattern '^version = "([^"]+)"' |
        Select-Object -First 1).Matches[0].Groups[1].Value
    $remote = "https://github.com/$Repo.git"

    # The files: HEAD's tree without the private paths, built in a scratch index so
    # the real index and working tree stay as they are.
    $env:GIT_INDEX_FILE = $index
    Invoke-Git read-tree HEAD | Out-Null
    foreach ($path in $Private) {
        Invoke-Git rm -r -q --cached --ignore-unmatch -- $path | Out-Null
    }
    $tree = (Invoke-Git write-tree).Trim()
    Remove-Item env:GIT_INDEX_FILE

    # The parent: the public main, when there is one.
    $parent = $null
    $heads = & git ls-remote $remote refs/heads/main
    if ($LASTEXITCODE -ne 0) { throw "could not reach $remote" }
    if ($heads) {
        Invoke-Git fetch -q $remote '+refs/heads/main:refs/public/main' | Out-Null
        $parent = (Invoke-Git rev-parse refs/public/main).Trim()
        $parentTree = (Invoke-Git rev-parse "$parent^{tree}").Trim()
    }

    if ($parent -and $parentTree -eq $tree) {
        Write-Output 'The public repository already has these files.'
        $commit = $parent
    } else {
        if (-not $Message) { $Message = "Rillune $version" }
        $commitArgs = @('commit-tree', $tree, '-m', $Message)
        if ($parent) { $commitArgs += @('-p', $parent) }
        $commit = (Invoke-Git @commitArgs).Trim()
        Invoke-Git push -q $remote "${commit}:refs/heads/main" | Out-Null
        Invoke-Git update-ref refs/public/main $commit | Out-Null
        Write-Output "Published $commit to $Repo main."
    }

    if ($Release) {
        # gh, like git, says "not found" on stderr; its exit code is what counts.
        $ErrorActionPreference = 'Continue'
        $tag = "v$version"
        $setup = Join-Path $root "dist\Rillune-Setup-$version.exe"
        if (-not (Test-Path -LiteralPath $setup)) {
            throw "No installer at $setup. Run tools\package-windows.ps1 first."
        }
        & gh release view $tag --repo $Repo *> $null
        if ($LASTEXITCODE -eq 0) { throw "Release $tag already exists. Raise the version in Cargo.toml first." }
        $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $setup).Hash.ToLowerInvariant()
        $sumFile = "$setup.sha256"
        # As sha256sum writes it, so it can be checked by hand too.
        [IO.File]::WriteAllText($sumFile, "$hash  $(Split-Path -Leaf $setup)`n")
        $files = @($setup, $sumFile)
        # The phone app, when tools\build-mobile.ps1 made one signed with the real key.
        $apk = Join-Path $root "dist\Rillune-$version.apk"
        if (Test-Path -LiteralPath $apk) {
            $apkHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $apk).Hash.ToLowerInvariant()
            [IO.File]::WriteAllText("$apk.sha256", "$apkHash  $(Split-Path -Leaf $apk)`n")
            $files += $apk, "$apk.sha256"
        }
        $written = Join-Path $root "packaging\release-$version.md"
        if (-not $Notes -and (Test-Path -LiteralPath $written)) {
            & gh release create $tag @files --repo $Repo --target $commit --title "Rillune $version" --notes-file $written
        } else {
            if (-not $Notes) { $Notes = "Rillune $version" }
            & gh release create $tag @files --repo $Repo --target $commit --title "Rillune $version" --notes $Notes
        }
        if ($LASTEXITCODE -ne 0) { throw 'gh release create failed' }
        Write-Output "Released $tag with $(Split-Path -Leaf $setup) (sha256 $hash)."
        & (Join-Path $PSScriptRoot 'sign-release.ps1') -Tag $tag -Repo $Repo
        Write-Output 'When the Release workflow has attached the Linux and Mac packages, run .\tools\sign-release.ps1 again.'
    }
} finally {
    if ($env:GIT_INDEX_FILE) { Remove-Item env:GIT_INDEX_FILE }
    Remove-Item -LiteralPath $index -ErrorAction SilentlyContinue
    Pop-Location
}
