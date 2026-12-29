# Releasing BD2ISO

The [Windows workflow](.github/workflows/windows.yml) tests pull requests and pushes to `main`. A push of a matching version tag also creates a **draft** GitHub Release. Publishing the draft is a separate manual step.

## Prepare a version

1. Keep the app version in [Cargo.toml](native/crates/bd2iso/Cargo.toml), the [Windows manifest](native/crates/bd2iso/assets/app.manifest) and the [portable guide](native/README.md) in sync. Use four components in the Windows manifest, for example `0.3.1.0` for `v0.3.1`. Update the Cargo lockfile if a package version changes.
2. Run the same checks locally from the repository root. Use the intended version tag.

   ```powershell
   pwsh -NoProfile -File .\scripts\package.ps1 -ReleaseTag v0.3.1
   ```

   On an interactive Windows desktop, also run the drag-selection check. It briefly opens a test window and exercises all three text fields.

   ```powershell
   cargo test --manifest-path native/Cargo.toml --locked --offline -p bd2iso --bin BD2ISO drag_selection -- --ignored
   ```

3. Extract the ZIP to an empty directory. Use a small synthetic disc folder to check title selection, the two editable names, image creation and **Compare all files**. Keep test images, logs, local paths and personal media out of Git.
   - In **ISO file name**, drag back and forth over both a short name and a name wider than the field. Keep the start of the selection fixed. The highlighted text should stay highlighted as the other end moves and scrolls past the edge.
   - Repeat in **Volume label** and **Output folder**. Check that typing replaces only the selection, undo restores the text and the destination preview still updates.
4. Review the source changes. Confirm the commit is on `main` and that its Windows build passed. For the first release, review repository visibility and licensing before sharing any code.

## Create and review a draft

From the verified commit, create and push a new tag. Substitute the version being released. Keep published tags immutable.

```powershell
git tag -a v0.3.1 -m "BD2ISO v0.3.1"
git push origin refs/tags/v0.3.1
```

The Windows job builds from this tag with read-only repository access. Only the draft job has write access. It extracts the standalone executable from the ZIP, verifies the license and both hashes, then uses [GitHub CLI](https://cli.github.com/manual/gh_release_create) to create a draft against the existing tag.

Open **Releases**, select the draft and check the tag and target commit. The expected assets are `BD2ISO.exe`, `BD2ISO-<version>-windows-x64.zip` and `SHA256SUMS.txt`. GitHub also offers source archives for the tag. The ZIP contains only `BD2ISO.exe`, the portable `README.md` and `LICENSE`.

Download all three draft assets into an empty directory. Verify the downloaded build against its own manifest, since separate builds can have different hashes.

```powershell
$bundle = 'BD2ISO-0.3.1-windows-x64'
$zip = "$bundle.zip"
$lines = Get-Content -LiteralPath .\SHA256SUMS.txt
function Test-BdReleaseHash([string] $Path) {
    $sum = (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
    if ($lines -cnotcontains "$sum  $Path") { throw "Checksum mismatch for $Path" }
}
Test-BdReleaseHash $zip
Test-BdReleaseHash 'BD2ISO.exe'
Expand-Archive -LiteralPath $zip -DestinationPath $bundle
if ((Get-FileHash "$bundle/BD2ISO.exe").Hash -ne (Get-FileHash BD2ISO.exe).Hash) {
    throw 'The standalone and bundled executables differ.'
}
```

Check the downloaded executable with the same synthetic folder. Add the changes and known limitations to the draft, then select **Publish release** when ready. If a draft already exists, inspect it before retrying a failed run. The workflow does not overwrite an existing release.
