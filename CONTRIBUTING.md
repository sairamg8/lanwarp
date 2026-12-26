# Contributing to WarpDrop

Thank you for contributing to WarpDrop!

## Development Workflow

1. Create a focused feature or fix branch off `main` (`feat/<topic>` or `fix/<topic>`).
2. Keep every hand-written source file focused and at or under **300 lines**—split cleanly on module boundaries rather than growing monoliths.
3. Add integration or unit tests covering both the happy path and failure/resume behavior.
4. Run the local quality checks before opening a Pull Request:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

5. Open a Pull Request targeting `main` with clear verification steps.

## Releases

Tagged commits matching `v*` (for example `v0.1.0`) automatically build cross-platform release archives and `SHA256SUMS.txt` via `.github/workflows/release.yml`.
