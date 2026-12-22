# Contributing to Riles

Thanks for helping. Riles is at an early stage, so small and focused changes are easiest to review.

## Before you start

- Report bugs with the bug report template.
- For a large feature or a new dependency, open an issue first so we can agree on the approach.

## Making a change

1. Fork the repository and create a branch.
2. Keep file-system logic in `crates/riles-core` and UI code in `crates/riles-app`.
3. Add a test for changes to the engine. Tests that touch files must work only inside a temporary folder.
4. Run the same checks as CI:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

5. Open a pull request that explains what changed and why.

## Safety with user files

File operations must not silently overwrite or permanently delete the user's data. Changes to copy, move, rename or delete need tests.

## License

By contributing, you agree that your contributions are licensed under the [MIT License](LICENSE).
