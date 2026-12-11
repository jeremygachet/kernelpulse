# Release checklist

There is no CI: every release is built and verified locally, on both operating systems.

## Checklist

1. **Windows gate.** The resource budgets measured by the benchmark (task T26) must hold on Windows. If they do not, **there is no release**.
2. `cargo xtask check` is green on Linux **and** on Windows (no skipped step that matters: the Windows cross-check, `cargo deny`, `cargo audit` and coverage must have run).
3. `gitleaks` finds no secret in the working tree and the history.
4. `cargo build --release --locked` on each OS; copy the binaries into one empty folder per release.
5. `cargo xtask release-checksums <folder>` writes `<folder>/SHA256SUMS`.
6. Publish the binaries **and** `SHA256SUMS` together, and copy the SHA-256 values into the release notes.

## Verifying a download

Linux, in the folder holding the files and `SHA256SUMS`:

```
sha256sum -c SHA256SUMS
```

Windows (PowerShell), compare the output with the line of the file in `SHA256SUMS`:

```
Get-FileHash .\kernelpulse.exe -Algorithm SHA256
```

## Code signing for Windows binaries (study)

The SignPath Foundation offers free code signing for open-source software. Eligibility conditions to verify with the foundation before applying: public repository, an OSI-approved free licence (the repository now carries Apache-2.0; open point 10 of the plan), a released and documented project, and the foundation's signing policy. Decision: to be recorded here once the foundation has answered. Until then Windows binaries are unsigned, and the SHA-256 checksums are the integrity check.

## `cargo vet`

Evaluated and **not adopted in lot 1**: the audit cost is high for a dependency tree of this size. The [dependency review journal](security/DEPENDENCIES.md), checked by `cargo xtask check`, replaces it, together with `cargo deny` and `cargo audit`. To reconsider in lot 2.

## Repository settings (done by the owner, no action here)

Secret scanning, push protection and branch protection are configured by the repository owner in the GitHub settings. They are listed here for the record only.
