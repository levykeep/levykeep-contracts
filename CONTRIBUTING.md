# Contributing

Thanks for helping. Every issue lists what has to be true for the work to be accepted.

1. Comment on the issue, or apply through Drips Wave if it carries the Wave label.
2. Wait to be assigned, then fork the repository and make a branch.
3. Keep the pull request to one issue and add tests for what you change.
4. Run the checks below. CI runs the same ones.
5. Open the pull request and link the issue with `Closes #123`.

## Setup

Install [Rust](https://rustup.rs) and [Stellar CLI](https://developers.stellar.org/docs/tools/cli) 30 or newer. `rust-toolchain.toml` selects the toolchain and the WASM target.

## Checks

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
stellar contract build --locked --out-dir out
```

## Style

- No `unwrap()` outside tests, and no floating point. Shares are in basis points.
- Use checked arithmetic for token amounts.
- Write state before moving tokens.
- Every function that changes state needs a test for the wrong signer.
- Commit messages use `type(scope): description`, for example `feat(fund): add interest on arrears`.

If a change touches more than one Levykeep repository, open one pull request in each. Contract changes are merged and deployed first.
